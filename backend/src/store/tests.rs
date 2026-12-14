// SPDX-License-Identifier: MPL-2.0
// Copyright (c) 2023–2026 BluInk

use super::{DATABASE_NAME, Error, Store};
use rusqlite::Connection;
use std::sync::Arc;
use uuid::Uuid;

fn generation(store: &Store) -> i64 {
    store
        .read(|connection| {
            Ok(connection
                .query_row("SELECT generation FROM project_state", [], |row| row.get(0))?)
        })
        .unwrap()
}

#[test]
fn callers_share_one_project_writer_queue() {
    let root = tempfile::tempdir().unwrap();
    drop(Store::create(root.path(), Uuid::now_v7()).unwrap());
    let first = Store::shared(root.path()).unwrap();
    let second = Store::shared(root.path()).unwrap();
    assert!(Arc::ptr_eq(&first, &second));
}

#[test]
fn saves_are_durable_and_failed_operations_are_atomic() {
    let root = tempfile::tempdir().unwrap();
    let id = Uuid::now_v7();
    let store = Store::create(root.path(), id).unwrap();
    store
        .write(|connection| {
            connection.execute("UPDATE project_state SET generation=1", [])?;
            Ok(())
        })
        .unwrap();
    let failure = store.write(|connection| {
        connection.execute("UPDATE project_state SET generation=2", [])?;
        Err::<(), _>(Error::Invalid("Rejected fixture".to_owned()))
    });
    assert!(failure.is_err());
    assert_eq!(generation(&store), 1);
    drop(store);
    let reopened = Store::open(root.path()).unwrap();
    assert_eq!(generation(&reopened), 1);
    assert_eq!(
        reopened.path().canonicalize().unwrap(),
        root.path().join(DATABASE_NAME).canonicalize().unwrap()
    );
    assert!(Store::create(root.path(), Uuid::now_v7()).is_err());
}

#[test]
fn readers_keep_a_snapshot_while_another_connection_commits() {
    let root = tempfile::tempdir().unwrap();
    let store = Store::create(root.path(), Uuid::now_v7()).unwrap();
    let other = Store::open(root.path()).unwrap();
    store
        .read(|connection| {
            let read = || {
                connection.query_row::<i64, _, _>(
                    "SELECT generation FROM project_state",
                    [],
                    |row| row.get(0),
                )
            };
            assert_eq!(read()?, 0);
            other.write(|writer| {
                writer.execute("UPDATE project_state SET generation=1", [])?;
                Ok(())
            })?;
            assert_eq!(read()?, 0);
            Ok(())
        })
        .unwrap();
    assert_eq!(generation(&store), 1);
}

#[test]
fn concurrent_writers_serialize_without_losing_updates() {
    let root = tempfile::tempdir().unwrap();
    let store = Arc::new(Store::create(root.path(), Uuid::now_v7()).unwrap());
    let threads: Vec<_> = (0..8)
        .map(|_| {
            let store = Arc::clone(&store);
            std::thread::spawn(move || {
                for _ in 0..10 {
                    store
                        .write(|connection| {
                            connection
                                .execute("UPDATE project_state SET generation=generation+1", [])?;
                            Ok(())
                        })
                        .unwrap();
                }
            })
        })
        .collect();
    for thread in threads {
        thread.join().unwrap();
    }
    assert_eq!(generation(&store), 80);
}

#[test]
fn readers_and_the_writer_overwrite_deleted_content() {
    let root = tempfile::tempdir().unwrap();
    let store = Store::create(root.path(), Uuid::now_v7()).unwrap();
    // SQLite reports FAST as 2.
    let fast = |transaction: &rusqlite::Transaction<'_>| {
        Ok(transaction.pragma_query_value(None, "secure_delete", |row| row.get::<_, i64>(0))?)
    };
    assert_eq!(store.read(fast).unwrap(), 2);
    assert_eq!(store.write(fast).unwrap(), 2);
}

#[test]
fn newer_schema_is_refused_without_mutating_it() {
    let root = tempfile::tempdir().unwrap();
    let connection = Connection::open(root.path().join(DATABASE_NAME)).unwrap();
    connection.pragma_update(None, "user_version", 99).unwrap();
    connection
        .execute_batch("CREATE TABLE preserved(value TEXT); INSERT INTO preserved VALUES('kept')")
        .unwrap();
    assert!(Store::open(root.path()).is_err());
    assert!(Store::create(root.path(), Uuid::now_v7()).is_err());
    let mode: String = connection
        .pragma_query_value(None, "journal_mode", |row| row.get(0))
        .unwrap();
    assert_eq!(mode, "delete");
    assert_eq!(
        connection
            .query_row::<String, _, _>("SELECT value FROM preserved", [], |row| row.get(0))
            .unwrap(),
        "kept"
    );
}

#[test]
fn a_body_is_one_row_replaced_whole_and_survives_reopening() {
    use super::body::{self, PreparedBody};
    use serde_json::json;

    let root = tempfile::tempdir().unwrap();
    let store = Store::create(root.path(), Uuid::now_v7()).unwrap();
    let content = json!({"ignoredFindings":[],"document":{"type":"doc","attrs":{"lang":"en"},"content":[
        {"type":"paragraph","attrs":{"id":"a"},"content":[{"type":"text","text":"one"}]}
    ]}});
    let changed = json!({"document":{"type":"doc","content":[
        {"type":"paragraph","attrs":{"id":"a"},"content":[{"type":"text","text":"changed"}]}
    ]}});
    let (first, second) = (
        PreparedBody::new(&content).unwrap(),
        PreparedBody::new(&changed).unwrap(),
    );
    assert_eq!(first.sha256, body::sha256(&content).unwrap());
    let id = store
        .write(move |transaction| {
            transaction.execute("INSERT INTO entity(id,uuid) VALUES (1,'body-test')", [])?;
            transaction.execute(
                "INSERT INTO item(id,header_json,title_sort,created_ms,modified_ms) VALUES (1,?1,'',0,0)",
                [json!({"id":"body-test","revision":"r","meta":{"type":"page","state":"active"}}).to_string()],
            )?;
            first.install(transaction, 1)?;
            assert_eq!(body::read(transaction, 1)?, content);
            second.install(transaction, 1)?;
            Ok(1)
        })
        .unwrap();
    drop(store);
    let store = Store::open(root.path()).unwrap();
    store
        .read(|transaction| {
            assert_eq!(body::read(transaction, id)?, changed);
            assert_eq!(
                transaction.query_row::<i64, _, _>(
                    "SELECT count(*) FROM item_body",
                    [],
                    |row| row.get(0)
                )?,
                1
            );
            Ok(())
        })
        .unwrap();
}

#[test]
fn change_feed_preserves_atomic_batches_tombstones_and_cursor_recovery() {
    use super::changes::{self, Change};
    use crate::domain::project::types::ItemType;
    use crate::store::changes::{ChangeCursor, ChangeDomain, ChangeOperation};
    use std::collections::BTreeSet;
    let root = tempfile::tempdir().unwrap();
    let store = Store::create(root.path(), Uuid::now_v7()).unwrap();
    let initial = store.read_changes(None).unwrap();
    assert!(!initial.reset);
    store
        .write(|transaction| {
            changes::publish(
                transaction,
                &BTreeSet::from([ChangeDomain::Items]),
                &[
                    Change {
                        id: "b",
                        item_type: ItemType::Task,
                        operation: ChangeOperation::Delete,
                        revision: None,
                    },
                    Change {
                        id: "a",
                        item_type: ItemType::Page,
                        operation: ChangeOperation::Upsert,
                        revision: Some("r1"),
                    },
                ],
            )?;
            Ok(())
        })
        .unwrap();
    let result = store.read_changes(Some(&initial.cursor)).unwrap();
    assert_eq!(result.batches.len(), 1);
    assert_eq!(result.batches[0].items.len(), 2);
    assert_eq!(result.batches[0].items[0].id, "a");
    assert_eq!(result.batches[0].items[1].id, "b");
    assert!(matches!(
        result.batches[0].items[1].operation,
        ChangeOperation::Delete
    ));
    assert!(!result.has_more);
    let wrong = ChangeCursor {
        epoch: "different".to_owned(),
        generation: "0".to_owned(),
    };
    assert!(store.read_changes(Some(&wrong)).unwrap().reset);
    let future = ChangeCursor {
        epoch: initial.cursor.epoch.clone(),
        generation: "100".to_owned(),
    };
    assert!(store.read_changes(Some(&future)).unwrap().reset);
    store
        .write(|transaction| changes::prune(transaction, i64::MAX))
        .unwrap();
    assert!(store.read_changes(Some(&initial.cursor)).unwrap().reset);
    assert!(!store.read_changes(Some(&result.cursor)).unwrap().reset);
    let malformed = ChangeCursor {
        epoch: initial.cursor.epoch,
        generation: "-1".to_owned(),
    };
    assert!(store.read_changes(Some(&malformed)).is_err());
}

#[test]
fn large_transaction_emits_domain_reset_instead_of_partial_ids() {
    use super::changes::{self, Change};
    use crate::domain::project::types::ItemType;
    use crate::store::changes::{ChangeDomain, ChangeOperation};
    use std::collections::BTreeSet;
    let root = tempfile::tempdir().unwrap();
    let store = Store::create(root.path(), Uuid::now_v7()).unwrap();
    let initial = store.read_changes(None).unwrap();
    store
        .write(|transaction| {
            let ids: Vec<_> = (0..513).map(|n| n.to_string()).collect();
            let changes: Vec<_> = ids
                .iter()
                .map(|id| Change {
                    id,
                    item_type: ItemType::Page,
                    operation: ChangeOperation::Upsert,
                    revision: None,
                })
                .collect();
            changes::publish(
                transaction,
                &BTreeSet::from([ChangeDomain::Items]),
                &changes,
            )?;
            Ok(())
        })
        .unwrap();
    let result = store.read_changes(Some(&initial.cursor)).unwrap();
    assert!(result.batches[0].reset);
    assert!(result.batches[0].items.is_empty());
    assert_eq!(result.cursor.generation, "1");
}

#[test]
fn a_metadata_edit_never_reads_content_and_both_revisions_keep_their_digests() {
    use super::item::{self, ExpectedRevision, PreparedItem};
    use serde_json::json;
    let root = tempfile::tempdir().unwrap();
    let store = Store::create(root.path(), Uuid::now_v7()).unwrap();
    let value = crate::store::commands::assemble_item(&json!({
        "meta":{"type":"page","title":"First"},"pins":["01a0e2a0-0000-7000-8000-000000007001","01a0e2a0-0000-7000-8000-000000007002"],
        "content":{"document":{"type":"doc","content":[{"type":"paragraph","attrs":{"id":"first"},"content":[{"type":"text","text":"Original prose"}]}]}}
    }),None,"Europe/London").unwrap();
    let prepared = PreparedItem::new(&value).unwrap();
    store
        .write(move |transaction| prepared.install(transaction, ExpectedRevision::New))
        .unwrap();
    let uuid = value["id"].as_str().unwrap().to_owned();
    let first_revision = value["revision"].as_str().unwrap().to_owned();
    assert_eq!(
        store
            .read(|transaction| item::read(transaction, &uuid, true))
            .unwrap()
            .unwrap(),
        value
    );
    let uuid_for_write = uuid.clone();
    let expected = first_revision.clone();
    store
        .write(move |transaction| {
            use rusqlite::hooks::{AuthAction, AuthContext, Authorization};
            transaction.flush_prepared_statement_cache();
            transaction.authorizer(Some(|context: AuthContext<'_>| match context.action {
                AuthAction::Read {
                    table_name: "item_body",
                    column_name: "content_json",
                    ..
                } => Authorization::Deny,
                _ => Authorization::Allow,
            }))?;
            let edited = item::edit_metadata(
                transaction,
                &uuid_for_write,
                &expected,
                json!({"title":"Changed title only"}).as_object().unwrap(),
            );
            transaction.authorizer(None::<fn(AuthContext<'_>) -> Authorization>)?;
            edited?;
            Ok(())
        })
        .unwrap();
    store
        .read(|transaction| {
            let header = item::read_header(transaction, &uuid)?.unwrap();
            // The editor still holding the first revision can prove its base.
            assert!(item::base_matches(
                transaction,
                header.id,
                &first_revision,
                &value
            )?);
            let mut forged = value.clone();
            forged["content"]["document"]["content"][0]["content"][0]["text"] = json!("Forged");
            assert!(!item::base_matches(
                transaction,
                header.id,
                &first_revision,
                &forged
            )?);
            let current = item::read(transaction, &uuid, false)?.unwrap();
            assert!(current.get("content").is_none());
            assert_eq!(current["meta"]["title"], "Changed title only");
            assert_eq!(current["pins"], value["pins"]);
            assert_eq!(
                transaction.query_row::<i64, _, _>(
                    "SELECT count(*) FROM revision_hash",
                    [],
                    |row| row.get(0)
                )?,
                2
            );
            assert!(matches!(
                item::check_revision(Some(&header), ExpectedRevision::Exact(&first_revision)),
                Err(Error::RevisionConflict)
            ));
            Ok(())
        })
        .unwrap();
}

#[test]
fn receipts_replay_only_identical_requests() {
    use super::item::{ExpectedRevision, PreparedItem};
    use super::receipts::{self, Submission};
    use serde_json::json;
    let root = tempfile::tempdir().unwrap();
    let store = Store::create(root.path(), Uuid::now_v7()).unwrap();
    let value = crate::store::commands::assemble_item(&json!({
        "meta":{"type":"page","title":"Receipt"},
        "content":{"document":{"type":"doc","content":[{"type":"paragraph","attrs":{"id":"first"}}]}}
    }),None,"Europe/London").unwrap();
    let revision = value["revision"].as_str().unwrap().to_owned();
    let prepared = PreparedItem::new(&value).unwrap();
    let (id, revision) = store
        .write(move |transaction| {
            let id = prepared.install(transaction, ExpectedRevision::New)?;
            let submission = Submission {
                item: id,
                device: "device-a",
                id: "submission-a",
                hash: "hash-a",
                base: &revision,
            };
            assert!(receipts::replay(transaction, &submission)?.is_none());
            receipts::complete(
                transaction,
                &submission,
                &revision,
                &json!({"kind":"ack","version":revision}),
            )?;
            Ok((id, revision))
        })
        .unwrap();
    drop(store);
    let store = Store::open(root.path()).unwrap();
    store
        .read(|transaction| {
            let mut submission = Submission {
                item: id,
                device: "device-a",
                id: "submission-a",
                hash: "hash-a",
                base: &revision,
            };
            assert_eq!(
                receipts::replay(transaction, &submission)?.unwrap(),
                json!({"kind":"ack","version":revision})
            );
            submission.hash = "different-request";
            assert!(receipts::replay(transaction, &submission).is_err());
            submission.device = "device-b";
            assert!(receipts::replay(transaction, &submission)?.is_none());
            Ok(())
        })
        .unwrap();
}

#[test]
fn a_rename_keeps_the_body_and_a_content_edit_replaces_it_in_place() {
    use super::item::{self, ExpectedRevision, PreparedItem};
    use serde_json::json;
    let root = tempfile::tempdir().unwrap();
    let store = Store::create(root.path(), Uuid::now_v7()).unwrap();
    let first = crate::store::commands::assemble_item(&json!({
        "meta":{"type":"page","title":"First"},
        "content":{"document":{"type":"doc","content":[{"type":"paragraph","attrs":{"id":"a"},"content":[{"type":"text","text":"Kept"}]}]}}
    }),None,"UTC").unwrap();
    let renamed = crate::store::commands::assemble_item(
        &json!({"id":first["id"],"meta":{"type":"page","title":"Renamed"}}),
        Some(&first),
        "UTC",
    )
    .unwrap();
    let edited = crate::store::commands::assemble_item(
        &json!({"id":first["id"],"meta":{"type":"page","title":"Renamed"},"content":{"document":{"type":"doc","content":[{"type":"paragraph","attrs":{"id":"a"},"content":[{"type":"text","text":"Changed"}]}]}}}),
        Some(&renamed),
        "UTC",
    )
    .unwrap();
    let state = |store: &Store| {
        store
            .read(|transaction| {
                Ok(transaction.query_row(
                    "SELECT count(*),max(content_sha256) FROM item_body",
                    [],
                    |row| Ok((row.get::<_, i64>(0)?, row.get::<_, String>(1)?)),
                )?)
            })
            .unwrap()
    };
    let r1 = first["revision"].as_str().unwrap().to_owned();
    let r2 = renamed["revision"].as_str().unwrap().to_owned();
    let prepared = PreparedItem::new(&first).unwrap();
    store
        .write(move |transaction| prepared.install(transaction, ExpectedRevision::New))
        .unwrap();
    let (bodies, digest) = state(&store);
    let prepared = PreparedItem::new(&renamed).unwrap();
    store
        .write(move |transaction| prepared.install(transaction, ExpectedRevision::Exact(&r1)))
        .unwrap();
    assert_eq!(state(&store), (bodies, digest.clone()));
    let prepared = PreparedItem::new(&edited).unwrap();
    store
        .write(move |transaction| prepared.install(transaction, ExpectedRevision::Exact(&r2)))
        .unwrap();
    let (after, changed) = state(&store);
    assert_eq!(after, bodies);
    assert_ne!(changed, digest);
    let id = first["id"].as_str().unwrap();
    let r1 = first["revision"].as_str().unwrap();
    store
        .read(|transaction| {
            let header = item::read_header(transaction, id)?.unwrap();
            assert!(item::base_matches(transaction, header.id, r1, &first)?);
            assert_eq!(item::read(transaction, id, true)?.unwrap(), edited);
            Ok(())
        })
        .unwrap();
}

#[test]
fn a_commit_wakes_subscribers_with_the_newest_head_only() {
    use super::changes::{self, ChangeDomain};
    use std::collections::BTreeSet;
    let root = tempfile::tempdir().unwrap();
    let store = Store::create(root.path(), Uuid::now_v7()).unwrap();
    let mut head = store.subscribe_changes();
    let before = head.borrow_and_update().clone();
    assert_eq!(before.generation, "0");
    let publish = |store: &Store| {
        store
            .write(|transaction| {
                changes::publish(transaction, &BTreeSet::from([ChangeDomain::Items]), &[])
            })
            .unwrap()
    };
    assert_eq!(publish(&store), 1);
    assert!(head.has_changed().unwrap());
    assert_eq!(head.borrow_and_update().generation, "1");
    // A burst while nobody reads arrives as one wake-up for its last commit.
    for _ in 0..5 {
        publish(&store);
    }
    assert!(head.has_changed().unwrap());
    assert_eq!(head.borrow_and_update().generation, "6");
    assert!(!head.has_changed().unwrap());
    // A write that fails publishes nothing.
    let _ = store.write(|transaction| {
        changes::publish(transaction, &BTreeSet::from([ChangeDomain::Items]), &[])?;
        Err::<(), _>(Error::Invalid("Rejected fixture".to_owned()))
    });
    assert!(!head.has_changed().unwrap());
    // A restore starts a new epoch: windows must reset rather than continue.
    let epoch = Uuid::now_v7().to_string();
    store
        .write({
            let epoch = epoch.clone();
            move |transaction| {
                transaction.execute(
                    "UPDATE project_state SET change_epoch=?1,change_floor=generation",
                    [epoch],
                )?;
                Ok(())
            }
        })
        .unwrap();
    assert!(head.has_changed().unwrap());
    assert_eq!(head.borrow_and_update().epoch, epoch);
    assert_ne!(epoch, before.epoch);
    drop(store);
    assert!(
        head.has_changed().is_err(),
        "closing the project ends the feed"
    );
}

#[test]
fn commits_from_another_process_wake_subscribers() {
    let root = tempfile::tempdir().unwrap();
    let store = Store::create(root.path(), Uuid::now_v7()).unwrap();
    let mut head = store.subscribe_changes();
    head.borrow_and_update();
    // Let the monitor see the database once before the other writer commits.
    std::thread::sleep(std::time::Duration::from_millis(1_500));
    let other = Connection::open(root.path().join(DATABASE_NAME)).unwrap();
    other
        .execute("UPDATE project_state SET generation=generation+7", [])
        .unwrap();
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_time()
        .build()
        .unwrap();
    runtime
        .block_on(async {
            tokio::time::timeout(std::time::Duration::from_secs(5), head.changed()).await
        })
        .expect("the monitor notices another connection's commit")
        .unwrap();
    assert_eq!(head.borrow().generation, "7");
}
