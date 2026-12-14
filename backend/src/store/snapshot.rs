// SPDX-License-Identifier: MPL-2.0
// Copyright (c) 2023–2026 BluInk

//! WAL-consistent database snapshots. This alone is not a full project backup:
//! the caller must independently copy the protected Git and local attachment object stores.

use super::{Error, Result, SCHEMA_VERSION, Store, body};
use rusqlite::{
    Connection, OpenFlags, Transaction,
    backup::{Backup, StepResult},
};
use serde::{Deserialize, Serialize};
use std::{
    fs::OpenOptions,
    path::Path,
    time::{Duration, Instant},
};

#[derive(Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct Snapshot {
    pub(crate) project_id: String,
    pub(crate) generation: i64,
    pub(crate) schema_version: i64,
    pub(crate) maintenance_pin: String,
}

/// The durable pin precedes snapshotting and remains owned by the caller on error.
pub(crate) fn create(store: &Store, pin: &str, destination: &Path) -> Result<Snapshot> {
    create_database(store.path(), pin, destination, SCHEMA_VERSION)
}

pub(super) fn create_database(
    path: &Path,
    pin: &str,
    destination: &Path,
    schema: i64,
) -> Result<Snapshot> {
    let source = Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_ONLY)?;
    source.busy_timeout(Duration::from_secs(5))?;
    let protected = source.query_row(
        "SELECT EXISTS(SELECT 1 FROM maintenance_pin WHERE id=?1)",
        [pin],
        |row| row.get::<_, bool>(0),
    )?;
    if !protected {
        return Err(Error::Invalid(
            "A database snapshot requires a durable maintenance pin.".to_owned(),
        ));
    }
    // Reserve only a new destination; never replace another backup or live database.
    let reserved = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(destination)?;
    drop(reserved);
    let mut output = Connection::open_with_flags(destination, OpenFlags::SQLITE_OPEN_READ_WRITE)?;
    {
        let backup = Backup::new(&source, &mut output)?;
        let deadline = Instant::now() + Duration::from_mins(30);
        loop {
            if Instant::now() >= deadline {
                return Err(Error::Busy);
            }
            // Copy in one step under one WAL read snapshot. Incremental steps
            // restart whenever the live writer commits between them.
            match backup.step(-1)? {
                StepResult::Done => break,
                StepResult::More | StepResult::Busy | StepResult::Locked => {
                    std::thread::sleep(Duration::from_millis(5));
                }
                _ => {
                    return Err(Error::Invalid(
                        "Unsupported SQLite backup progress.".to_owned(),
                    ));
                }
            }
        }
    }
    // A completed snapshot is one closed file; no committed WAL is left behind.
    output.pragma_update(None, "journal_mode", "DELETE")?;
    let snapshot = verify_schema(&output, pin, schema)?;
    drop(output);
    OpenOptions::new()
        .read(true)
        .write(true)
        .open(destination)?
        .sync_all()?;
    Ok(snapshot)
}

/// Verify private records as well as SQL pages and foreign keys.
pub(super) fn verify_schema(
    connection: &Connection,
    pin: &str,
    expected_schema: i64,
) -> Result<Snapshot> {
    let integrity: String = connection.query_row("PRAGMA integrity_check", [], |row| row.get(0))?;
    if integrity != "ok" {
        return Err(Error::Invalid(format!(
            "Database snapshot integrity check failed: {integrity}"
        )));
    }
    if connection.prepare("PRAGMA foreign_key_check")?.exists([])? {
        return Err(Error::Invalid(
            "Database snapshot has broken foreign keys.".to_owned(),
        ));
    }
    let schema_version = connection.pragma_query_value(None, "user_version", |row| row.get(0))?;
    if schema_version != expected_schema {
        return Err(Error::Invalid(
            "Database snapshot schema is not supported by this build.".to_owned(),
        ));
    }
    let present: bool = connection.query_row(
        "SELECT EXISTS(SELECT 1 FROM maintenance_pin WHERE id=?1)",
        [pin],
        |row| row.get(0),
    )?;
    if !present {
        return Err(Error::Invalid(
            "Snapshot is missing its maintenance protection record.".to_owned(),
        ));
    }
    verify_bodies(connection)?;
    let (project_id, generation) = connection.query_row(
        "SELECT project_uuid,generation FROM project_state WHERE singleton=1",
        [],
        |row| Ok((row.get(0)?, row.get(1)?)),
    )?;
    Ok(Snapshot {
        project_id,
        generation,
        schema_version,
        maintenance_pin: pin.to_owned(),
    })
}

/// Every item has its content, and each content matches the digest its
/// revision recorded, so a damaged copy is refused before it is restored.
fn verify_bodies(connection: &Connection) -> Result<()> {
    let missing: bool = connection.query_row(
        "SELECT EXISTS(SELECT 1 FROM item i LEFT JOIN item_body b ON b.item_id=i.id WHERE b.item_id IS NULL)",
        [],
        |row| row.get(0),
    )?;
    if missing {
        return Err(Error::Invalid(
            "Snapshot has an item without content.".to_owned(),
        ));
    }
    let mut statement =
        connection.prepare("SELECT content_json,content_sha256 FROM item_body ORDER BY item_id")?;
    let mut rows = statement.query([])?;
    while let Some(row) = rows.next()? {
        let content: serde_json::Value = serde_json::from_str(&row.get::<_, String>(0)?)?;
        if body::sha256(&content)? != row.get::<_, String>(1)? {
            return Err(Error::Invalid(
                "Snapshot content does not match its checksum.".to_owned(),
            ));
        }
    }
    Ok(())
}

/// Finalize an unpublished backup verified in this transaction. Pending Git
/// work and unrelated maintenance owners remain available for startup recovery.
pub(super) fn prepare_restore(
    transaction: &Transaction<'_>,
    snapshot: &Snapshot,
    steps: &[super::migrations::Step],
) -> Result<()> {
    transaction.execute(
        "DELETE FROM maintenance_pin WHERE id=?1",
        [&snapshot.maintenance_pin],
    )?;
    transaction.execute(
        "UPDATE project_state SET change_epoch=?1,change_floor=generation WHERE singleton=1",
        [uuid::Uuid::now_v7().to_string()],
    )?;
    transaction.execute("DELETE FROM change_batch", [])?;
    super::migrations::apply_steps(transaction, steps)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::store::maintenance;
    use uuid::Uuid;

    #[test]
    fn snapshot_includes_uncheckpointed_wal_and_private_receipts_and_restores_new_epoch() {
        let root = tempfile::tempdir().unwrap();
        let store = Store::create(root.path(), Uuid::now_v7()).unwrap();
        let item = crate::store::commands::assemble_item(&serde_json::json!({
            "meta":{"type":"page","title":"Private draft"},
            "content":{"document":{"type":"doc","content":[{"type":"paragraph","attrs":{"id":"body"}}]}}
        }),None,"UTC").unwrap();
        let revision = item["revision"].as_str().unwrap().to_owned();
        let prepared = crate::store::item::PreparedItem::new(&item).unwrap();
        store
            .write(move |transaction| {
                let id =
                    prepared.install(transaction, crate::store::item::ExpectedRevision::New)?;
                crate::store::receipts::complete(
                    transaction,
                    &crate::store::receipts::Submission {
                        item: id,
                        device: "offline-device",
                        id: "lost-ack",
                        hash: "request-hash",
                        base: &revision,
                    },
                    &revision,
                    &serde_json::json!({"accepted":revision}),
                )?;
                transaction.execute("UPDATE project_state SET generation=17", [])?;
                Ok(())
            })
            .unwrap();
        let destination = root.path().join("backup.sqlite3");
        assert!(create(&store, "missing", &destination).is_err());
        let pin = maintenance::protect(&store, "backup", &destination).unwrap();
        let saved = create(&store, &pin.id, &destination).unwrap();
        assert_eq!(saved.generation, 17);
        assert!(create(&store, &pin.id, &destination).is_err());
        let mut copy = Connection::open(&destination).unwrap();
        assert_eq!(
            copy.query_row::<i64, _, _>("SELECT count(*) FROM submission", [], |row| row.get(0))
                .unwrap(),
            1
        );
        let old_epoch: String = copy
            .query_row("SELECT change_epoch FROM project_state", [], |row| {
                row.get(0)
            })
            .unwrap();
        copy.execute("INSERT INTO maintenance_pin(id,kind,destination,created_ms) VALUES ('unrelated','migration','other',0)",[]).unwrap();
        let tx = copy.transaction().unwrap();
        let verified = verify_schema(&tx, &pin.id, SCHEMA_VERSION).unwrap();
        assert_eq!(verified, saved);
        prepare_restore(&tx, &verified, &[]).unwrap();
        tx.commit().unwrap();
        let new_epoch: String = copy
            .query_row("SELECT change_epoch FROM project_state", [], |row| {
                row.get(0)
            })
            .unwrap();
        assert_ne!(old_epoch, new_epoch);
        assert_eq!(
            copy.query_row::<i64, _, _>(
                "SELECT count(*) FROM maintenance_pin WHERE id<>'unrelated'",
                [],
                |row| row.get(0)
            )
            .unwrap(),
            0
        );
        assert!(
            copy.query_row::<bool, _, _>(
                "SELECT EXISTS(SELECT 1 FROM maintenance_pin WHERE id='unrelated')",
                [],
                |row| row.get(0)
            )
            .unwrap()
        );
        // A completed/restored backup never implicitly releases its live source pin.
        assert!(store.read(maintenance::protected).unwrap());
        maintenance::release(&store, pin).unwrap();
        assert!(!store.read(maintenance::protected).unwrap());
    }

    #[test]
    fn altered_content_fails_snapshot_verification_and_keeps_live_pin() {
        let root = tempfile::tempdir().unwrap();
        let store = Store::create(root.path(), Uuid::now_v7()).unwrap();
        let prepared = body::PreparedBody::new(&serde_json::json!({"document":{"type":"doc","content":[{"type":"paragraph","attrs":{"id":"a"}}]}})).unwrap();
        store
            .write(move |transaction| {
                transaction.execute("INSERT INTO entity(id,uuid) VALUES (1,'snapshot-test')", [])?;
                transaction.execute(
                    "INSERT INTO item(id,header_json,title_sort,created_ms,modified_ms) VALUES (1,?1,'',0,0)",
                    [serde_json::json!({"id":"snapshot-test","revision":"r","meta":{"type":"page","state":"active"}}).to_string()],
                )?;
                prepared.install(transaction, 1)?;
                transaction.execute(
                    "UPDATE item_body SET content_json='{\"document\":{\"type\":\"doc\"}}'",
                    [],
                )?;
                Ok(())
            })
            .unwrap();
        let destination = root.path().join("broken.sqlite3");
        let pin = maintenance::protect(&store, "backup", &destination).unwrap();
        assert!(
            create(&store, &pin.id, &destination)
                .unwrap_err()
                .to_string()
                .contains("checksum")
        );
        drop(store);
        assert!(
            Store::open(root.path())
                .unwrap()
                .read(maintenance::protected)
                .unwrap()
        );
    }
}
