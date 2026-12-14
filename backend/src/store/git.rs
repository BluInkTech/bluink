// SPDX-License-Identifier: MPL-2.0
// Copyright (c) 2023–2026 BluInk

//! Durable portable mappings, checkpoint captures and ref acknowledgements. A
//! checkpoint reads its dirty sources inside one SQLite read snapshot and builds
//! Git objects as it goes, outside the writer.

use std::{collections::BTreeMap, path::Path};

use rusqlite::{OptionalExtension, Transaction, params};
use serde_json::Value;

use crate::domain::project::identity::ItemId;

use super::{Error, Result, item};

pub(crate) const SCHEMA: &str = include_str!("git_schema.sql");
pub(crate) mod history;

#[cfg(test)]
mod tests;

/// The dirty path generations one checkpoint read, in one snapshot.
#[derive(Clone, Debug)]
pub(crate) struct Capture {
    pub(crate) expected_head: Option<String>,
    pub(crate) paths: Vec<(String, i64)>,
}

#[derive(Debug)]
pub(crate) enum CapturedSource {
    Deleted,
    Json(Value),
    /// An edge file's exact bytes.
    Text(Vec<u8>),
    Asset {
        oid: String,
        size: u64,
    },
}

#[derive(Clone, Debug)]
pub(crate) struct Operation {
    pub(crate) id: String,
    /// Only checkpoints capture dirty paths; an accepted sync or restore has none.
    pub(crate) captured: Option<Vec<(String, i64)>>,
    pub(crate) expected_head: Option<String>,
    pub(crate) candidate_head: String,
    pub(crate) references: BTreeMap<String, String>,
}

fn invalid(message: impl Into<String>) -> Error {
    Error::Invalid(message.into())
}

fn portable_path(path: &str) -> Result<()> {
    crate::versioning::checkpoints::validate_path(path).map_err(|error| invalid(error.to_string()))
}

pub(crate) fn expected_head(transaction: &Transaction<'_>) -> Result<Option<String>> {
    Ok(transaction.query_row(
        "SELECT expected_head FROM git_state WHERE singleton=1",
        [],
        |row| row.get(0),
    )?)
}

/// Call in the transaction installing this exact canonical revision.
pub(crate) fn mark_item_dirty(
    transaction: &Transaction<'_>,
    uuid: &str,
    revision: &str,
    generation: i64,
) -> Result<()> {
    let identity = ItemId::try_from(uuid).map_err(invalid)?;
    let path = identity
        .path(Path::new(""))
        .to_string_lossy()
        .replace('\\', "/");
    let id: i64 = transaction
        .query_row(
            "SELECT id FROM item WHERE uuid=?1 AND revision=?2",
            params![uuid, revision],
            |row| row.get(0),
        )
        .optional()?
        .ok_or(Error::RevisionConflict)?;
    transaction.execute("INSERT INTO dirty_path(path,generation,operation,source_kind,item_id,revision_uuid)
        VALUES (?1,?2,'upsert','item',?3,?4) ON CONFLICT(path) DO UPDATE SET
        generation=excluded.generation,operation=excluded.operation,source_kind=excluded.source_kind,
        item_id=excluded.item_id,revision_uuid=excluded.revision_uuid", params![path,generation,id,revision])?;
    Ok(())
}

/// The old source may already be deleted; the portable delete remains durable.
pub(crate) fn mark_deleted(
    transaction: &Transaction<'_>,
    path: &str,
    generation: i64,
) -> Result<()> {
    portable_path(path)?;
    transaction.execute("INSERT INTO dirty_path(path,generation,operation,source_kind)
        VALUES (?1,?2,'delete','record') ON CONFLICT(path) DO UPDATE SET
        generation=excluded.generation,operation='delete',source_kind='record',item_id=NULL,revision_uuid=NULL",
        params![path,generation])?;
    Ok(())
}

pub(crate) fn put_record(
    transaction: &Transaction<'_>,
    path: &str,
    value: &Value,
    revision: &str,
    generation: i64,
) -> Result<()> {
    crate::versioning::checkpoints::validate_record_path(path)
        .map_err(|error| invalid(error.to_string()))?;
    ItemId::try_from(revision).map_err(invalid)?;
    if path.starts_with("stats/") && !super::activity::install(transaction, path, value)? {
        return Ok(());
    }
    if path == "bluink.json" {
        let config =
            crate::domain::project::config::parse_project_config(&serde_json::to_vec(value)?)
                .map_err(invalid)?;
        let project: String =
            transaction.query_row("SELECT project_uuid FROM project_state", [], |row| {
                row.get(0)
            })?;
        if config["id"].as_str() != Some(project.as_str()) {
            return Err(invalid("Project settings belong to another database."));
        }
    }
    transaction.execute("INSERT INTO project_record(path,canonical_json,revision,generation) VALUES (?1,?2,?3,?4)
        ON CONFLICT(path) DO UPDATE SET canonical_json=excluded.canonical_json,revision=excluded.revision,generation=excluded.generation",
        params![path,serde_json::to_string(value)?,revision,generation])?;
    mark_mapping(transaction, path, "record", generation)
}

/// A `VerifiedAsset` is constructed only after verified durable object installation.
pub(crate) fn put_asset(
    transaction: &Transaction<'_>,
    path: &str,
    owner: Option<i64>,
    asset: &crate::versioning::checkpoints::VerifiedAsset,
    generation: i64,
) -> Result<()> {
    crate::versioning::checkpoints::validate_asset_path(path)
        .map_err(|error| invalid(error.to_string()))?;
    if path.starts_with("assets/") {
        let owner = owner.ok_or_else(|| invalid("An item attachment requires its owner."))?;
        let uuid: String =
            transaction.query_row("SELECT uuid FROM entity WHERE id=?1", [owner], |row| {
                row.get(0)
            })?;
        if path.split('/').nth(2) != Some(uuid.as_str()) {
            return Err(invalid("Attachment path does not match its owner."));
        }
    } else if owner.is_some() {
        return Err(invalid("Theme attachments cannot have an item owner."));
    }
    record_asset(transaction, asset)?;
    transaction.execute("INSERT INTO asset_path(path,owner_id,oid,generation) VALUES (?1,?2,?3,?4)
        ON CONFLICT(path) DO UPDATE SET owner_id=excluded.owner_id,oid=excluded.oid,generation=excluded.generation",
        params![path,owner,asset.oid(),generation])?;
    mark_mapping(transaction, path, "asset", generation)
}

pub(super) fn record_asset(
    transaction: &Transaction<'_>,
    asset: &crate::versioning::checkpoints::VerifiedAsset,
) -> Result<()> {
    let size = i64::try_from(asset.size())
        .map_err(|_| invalid("Attachment exceeds SQLite size range."))?;
    let previous: Option<i64> = transaction
        .query_row(
            "SELECT size FROM asset WHERE oid=?1",
            [asset.oid()],
            |row| row.get(0),
        )
        .optional()?;
    if previous.is_some_and(|previous| previous != size) {
        return Err(invalid("Attachment identity has inconsistent size."));
    }
    transaction.execute(
        "INSERT INTO asset(oid,size,local_available) VALUES (?1,?2,1)
        ON CONFLICT(oid) DO UPDATE SET local_available=1",
        params![asset.oid(), size],
    )?;
    Ok(())
}

/// Mark an edge file for the next checkpoint, which captures it from the
/// relation rows of its bucket, or removes it when the bucket has none.
pub(crate) fn mark_relation(
    transaction: &Transaction<'_>,
    path: &str,
    generation: i64,
) -> Result<()> {
    if crate::domain::project::edge_files::parse_path(path).is_none() {
        return Err(invalid("Not an edge file path."));
    }
    mark_mapping(transaction, path, "relation", generation)
}

pub(super) fn mark_mapping(
    transaction: &Transaction<'_>,
    path: &str,
    kind: &str,
    generation: i64,
) -> Result<()> {
    transaction.execute("INSERT INTO dirty_path(path,generation,operation,source_kind) VALUES (?1,?2,'upsert',?3)
        ON CONFLICT(path) DO UPDATE SET generation=excluded.generation,operation='upsert',source_kind=excluded.source_kind,item_id=NULL,revision_uuid=NULL",
        params![path,generation,kind])?;
    Ok(())
}

/// List the dirty paths a checkpoint will read. Call in the read transaction
/// that then reads each with `captured_source`, so they form one snapshot.
pub(crate) fn capture(transaction: &Transaction<'_>, head: Option<&str>) -> Result<Capture> {
    if expected_head(transaction)?.as_deref() != head {
        return Err(invalid("Git head changed before capture."));
    }
    let stale:bool=transaction.query_row("SELECT EXISTS(SELECT 1 FROM dirty_path d LEFT JOIN item i ON i.id=d.item_id
        WHERE d.operation='upsert' AND d.source_kind='item' AND (i.id IS NULL OR i.revision<>d.revision_uuid))",[],|row|row.get(0))?;
    if stale {
        return Err(invalid(
            "Dirty item revision no longer matches canonical state.",
        ));
    }
    let paths = transaction
        .prepare_cached("SELECT path,generation FROM dirty_path ORDER BY path")?
        .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?
        .collect::<rusqlite::Result<_>>()?;
    Ok(Capture {
        expected_head: head.map(str::to_owned),
        paths,
    })
}

/// Read one dirty source as the capture's snapshot sees it.
pub(crate) fn captured_source(transaction: &Transaction<'_>, path: &str) -> Result<CapturedSource> {
    let (operation, kind, uuid): (String, String, Option<String>) = transaction.query_row(
        "SELECT d.operation,d.source_kind,e.uuid FROM dirty_path d LEFT JOIN entity e ON e.id=d.item_id WHERE d.path=?1",
        [path],
        |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
    )?;
    if operation == "delete" {
        return Ok(CapturedSource::Deleted);
    }
    match kind.as_str() {
        "item" => {
            let uuid = uuid.ok_or_else(|| invalid("Captured item missing."))?;
            item::read(transaction, &uuid, true)?
                .map(CapturedSource::Json)
                .ok_or_else(|| invalid("Captured item no longer exists."))
        }
        "record" => {
            let json: String = transaction.query_row(
                "SELECT canonical_json FROM project_record WHERE path=?1",
                [path],
                |row| row.get(0),
            )?;
            Ok(CapturedSource::Json(serde_json::from_str(&json)?))
        }
        "relation" => Ok(super::edges::capture(transaction, path)?
            .map_or(CapturedSource::Deleted, CapturedSource::Text)),
        "asset" => {
            let (oid, size): (String, i64) = transaction.query_row(
                "SELECT a.oid,a.size FROM asset_path p JOIN asset a ON a.oid=p.oid WHERE p.path=?1",
                [path],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )?;
            Ok(CapturedSource::Asset {
                oid,
                size: u64::try_from(size).map_err(|_| invalid("Invalid object size."))?,
            })
        }
        _ => Err(invalid("Unknown capture source.")),
    }
}

fn insert_operation(
    transaction: &Transaction<'_>,
    captured: Option<&[(String, i64)]>,
    expected: Option<&str>,
    candidate: &str,
    references: &BTreeMap<String, String>,
) -> Result<Operation> {
    if expected_head(transaction)?.as_deref() != expected {
        return Err(invalid("Git head changed during checkpoint construction."));
    }
    let id = uuid::Uuid::now_v7().to_string();
    transaction.execute(
        "INSERT INTO git_operation(id,captured_json,expected_head,candidate_head,recovery_json)
         VALUES (?1,?2,?3,?4,?5)",
        params![
            id,
            captured.map(serde_json::to_string).transpose()?,
            expected,
            candidate,
            serde_json::to_string(references)?
        ],
    )?;
    for oid in std::iter::once(candidate).chain(references.values().map(String::as_str)) {
        transaction.execute("INSERT INTO object_pin(owner_kind,owner_id,object_kind,object_id) VALUES ('git_operation',?1,'git',?2) ON CONFLICT DO NOTHING",params![id,oid])?;
    }
    Ok(Operation {
        id,
        captured: captured.map(<[_]>::to_vec),
        expected_head: expected.map(str::to_owned),
        candidate_head: candidate.to_owned(),
        references: references.clone(),
    })
}

pub(crate) fn prepare_checkpoint(
    transaction: &Transaction<'_>,
    capture: &Capture,
    candidate: &str,
) -> Result<Operation> {
    insert_operation(
        transaction,
        Some(&capture.paths),
        capture.expected_head.as_deref(),
        candidate,
        &BTreeMap::new(),
    )
}

/// An incoming candidate may replace canonical state only while every
/// acknowledged save is already part of the expected head.
pub(crate) fn begin_transition(transaction: &Transaction<'_>, head: &str) -> Result<()> {
    if expected_head(transaction)?.as_deref() != Some(head)
        || transaction.query_row("SELECT EXISTS(SELECT 1 FROM dirty_path)", [], |row| {
            row.get::<_, bool>(0)
        })?
    {
        return Err(Error::RevisionConflict);
    }
    Ok(())
}

/// Call after applying the candidate's complete delta in the transaction that
/// called `begin_transition`. Every dirty path then came from that delta and is
/// already in the candidate tree, so no capture is needed: acknowledgement only
/// advances the head. A later save records a new dirty path and survives.
pub(crate) fn prepare_transition(
    transaction: &Transaction<'_>,
    head: &str,
    candidate: &str,
    refs: &BTreeMap<String, String>,
) -> Result<Operation> {
    transaction.execute("DELETE FROM dirty_path", [])?;
    insert_operation(transaction, None, Some(head), candidate, refs)
}

pub(crate) fn pending_operations(transaction: &Transaction<'_>) -> Result<Vec<Operation>> {
    let mut statement = transaction.prepare_cached(
        "SELECT id,captured_json,expected_head,candidate_head,recovery_json FROM git_operation ORDER BY id",
    )?;
    let mut rows = statement.query([])?;
    let mut operations = Vec::new();
    while let Some(row) = rows.next()? {
        operations.push(Operation {
            id: row.get(0)?,
            captured: row
                .get::<_, Option<String>>(1)?
                .map(|json| serde_json::from_str(&json))
                .transpose()?,
            expected_head: row.get(2)?,
            candidate_head: row.get(3)?,
            references: serde_json::from_str(&row.get::<_, String>(4)?)?,
        });
    }
    Ok(operations)
}

/// Run only after observing candidate at the Git ref. Newer saves survive because
/// acknowledgement deletes only the path generations this checkpoint read.
/// Completed bookkeeping has no reader, so it is pruned with its pins.
pub(crate) fn acknowledge(
    transaction: &Transaction<'_>,
    operation: &Operation,
    observed_head: &str,
) -> Result<()> {
    if observed_head != operation.candidate_head {
        return Err(invalid("Git ref does not match the prepared checkpoint."));
    }
    let expected = expected_head(transaction)?;
    if expected.as_deref() != operation.expected_head.as_deref()
        && expected.as_deref() != Some(observed_head)
    {
        return Err(invalid("Unexpected checkpoint acknowledgement base."));
    }
    transaction.execute(
        "UPDATE git_state SET expected_head=?1 WHERE singleton=1",
        [observed_head],
    )?;
    if let Some(captured) = &operation.captured {
        let mut clear =
            transaction.prepare_cached("DELETE FROM dirty_path WHERE path=?1 AND generation=?2")?;
        for (path, generation) in captured {
            clear.execute(params![path, generation])?;
        }
    }
    transaction.execute(
        "DELETE FROM object_pin WHERE owner_kind='git_operation' AND owner_id=?1",
        [&operation.id],
    )?;
    transaction.execute("DELETE FROM git_operation WHERE id=?1", [&operation.id])?;
    Ok(())
}
