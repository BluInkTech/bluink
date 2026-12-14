// SPDX-License-Identifier: MPL-2.0
// Copyright (c) 2023–2026 BluInk

//! Bounded retention of receipts, revision digests and the change feed. SQLite keeps no old versions, so nothing else needs reclaiming.

#[cfg(test)]
mod tests;

use std::fs::{self, File, OpenOptions};
use std::path::PathBuf;
use std::time::{Duration, Instant};

use rusqlite::{Transaction, params};

use super::{Error, Result, Store};

pub(crate) const DRAFT_WINDOW_MS: i64 = 24 * 60 * 60 * 1_000;
/// How long a stale editor can still merge: its base's digests stay this long.
pub(crate) const BASE_WINDOW_MS: i64 = 30 * DRAFT_WINDOW_MS;
const PRUNE_ROWS: i64 = 128;
const PRUNE_BUDGET: Duration = Duration::from_millis(250);

/// One bounded pass every five minutes. Queued saves can run between writes.
#[derive(Default)]
pub(crate) struct Housekeeping {
    last_prune: Option<Instant>,
}

impl Housekeeping {
    pub(crate) fn tick(&mut self, store: &Store) -> Result<()> {
        let now = crate::time::epoch_millis(jiff::Timestamp::now());
        if self
            .last_prune
            .is_some_and(|last| last.elapsed() < Duration::from_mins(5))
        {
            return Ok(());
        }
        self.last_prune = Some(Instant::now());
        reclaim(store)?;
        super::render_pins::maintain(store, now)?;
        let pruned = prune(store, now)?;
        tracing::debug!(
            operation = "sqlite.retention",
            receipts = pruned.receipts,
            revision_hashes = pruned.revision_hashes,
            "Pruned expired project records"
        );
        // One editor publishes a batch per autosave; drain the expired feed
        // in short writes rather than a fixed handful per tick.
        let started = Instant::now();
        while store.write(move |tx| {
            if protected(tx)? {
                return Ok(false);
            }
            super::changes::prune(tx, now.saturating_sub(DRAFT_WINDOW_MS))
        })? && started.elapsed() < PRUNE_BUDGET
        {}
        Ok(())
    }
}

#[derive(Debug, Default)]
pub(crate) struct Pruned {
    pub(crate) receipts: usize,
    pub(crate) revision_hashes: usize,
}

/// Candidate scans use read snapshots. Each writer phase rechecks no more than
/// 128 exact keys.
pub(crate) fn prune(store: &Store, now_ms: i64) -> Result<Pruned> {
    Ok(Pruned {
        receipts: prune_target(store, now_ms, &EXPIRED_RECEIPTS)?,
        revision_hashes: prune_target(store, now_ms, &EXPIRED_REVISION_HASHES)?,
    })
}

struct PruneTarget {
    table: &'static str,
    keys: &'static [&'static str],
    predicate: &'static str,
}

/// A receipt answers a retry after a lost acknowledgement, which comes soon.
const EXPIRED_RECEIPTS: PruneTarget = PruneTarget {
    table: "submission",
    keys: &["item_id", "device_id", "submission_uuid"],
    predicate: "completed_ms<?1",
};
/// The current revision's digests always stay; older ones expire.
const EXPIRED_REVISION_HASHES: PruneTarget = PruneTarget {
    table: "revision_hash",
    keys: &["item_id", "revision_uuid"],
    predicate: "recorded_ms<?2
        AND NOT EXISTS(SELECT 1 FROM item i WHERE i.id=revision_hash.item_id
            AND i.revision=revision_hash.revision_uuid)",
};

fn candidates(
    store: &Store,
    now: i64,
    target: &PruneTarget,
) -> Result<Vec<Vec<rusqlite::types::Value>>> {
    let query = format!(
        "SELECT {} FROM {} WHERE {} LIMIT ?3",
        target.keys.join(","),
        target.table,
        target.predicate
    );
    store.read(|transaction| {
        if protected(transaction)? {
            return Ok(Vec::new());
        }
        let mut statement = transaction.prepare(&query)?;
        let rows = statement.query_map(
            params![
                now.saturating_sub(DRAFT_WINDOW_MS),
                now.saturating_sub(BASE_WINDOW_MS),
                PRUNE_ROWS
            ],
            |row| (0..target.keys.len()).map(|index| row.get(index)).collect(),
        )?;
        Ok(rows.collect::<rusqlite::Result<Vec<_>>>()?)
    })
}

/// Repeat bounded batches until the backlog is gone or this tick's budget is
/// spent, so retention keeps pace with sustained writes and bulk syncs.
/// Queued saves still run between batches.
fn prune_target(store: &Store, now: i64, target: &'static PruneTarget) -> Result<usize> {
    let started = Instant::now();
    let mut total = 0;
    loop {
        let rows = candidates(store, now, target)?;
        let full = i64::try_from(rows.len()).is_ok_and(|count| count >= PRUNE_ROWS);
        if rows.is_empty() {
            return Ok(total);
        }
        let deleted =
            store.write(move |transaction| delete_candidates(transaction, now, target, rows))?;
        total += deleted;
        if !full || deleted == 0 || started.elapsed() >= PRUNE_BUDGET {
            return Ok(total);
        }
    }
}

fn delete_candidates(
    transaction: &Transaction<'_>,
    now: i64,
    target: &PruneTarget,
    rows: Vec<Vec<rusqlite::types::Value>>,
) -> Result<usize> {
    if protected(transaction)? {
        return Ok(0);
    }
    let keys = target
        .keys
        .iter()
        .enumerate()
        .map(|(index, key)| format!("{key}=?{}", index + 3))
        .collect::<Vec<_>>()
        .join(" AND ");
    let query = format!(
        "DELETE FROM {} WHERE {keys} AND {}",
        target.table, target.predicate
    );
    let mut statement = transaction.prepare(&query)?;
    let mut deleted = 0;
    for row in rows {
        let values = [
            rusqlite::types::Value::Integer(now.saturating_sub(DRAFT_WINDOW_MS)),
            rusqlite::types::Value::Integer(now.saturating_sub(BASE_WINDOW_MS)),
        ]
        .into_iter()
        .chain(row);
        deleted += statement.execute(rusqlite::params_from_iter(values))?;
    }
    Ok(deleted)
}

/// Git and attachment pruning must consult the same durable guard before deleting objects.
pub(crate) fn protected(transaction: &Transaction<'_>) -> Result<bool> {
    Ok(
        transaction.query_row("SELECT EXISTS(SELECT 1 FROM maintenance_pin)", [], |row| {
            row.get(0)
        })?,
    )
}

/// A backup or export pin. Its owner holds an exclusive lock on a file named
/// after the pin for as long as it copies, so housekeeping in any process can
/// tell a running copy from one whose process stopped without releasing it.
pub(crate) struct Pin {
    pub(crate) id: String,
    lock: File,
    path: PathBuf,
}

fn lock_path(store: &Store, id: &str) -> Result<PathBuf> {
    let root = store
        .path()
        .parent()
        .ok_or_else(|| Error::Invalid("Project database has no parent directory.".to_owned()))?;
    Ok(root.join(".maintenance").join(format!("{id}.lock")))
}

fn open_lock(path: &std::path::Path) -> Result<File> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    Ok(OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(false)
        .open(path)?)
}

pub(crate) fn protect(store: &Store, kind: &str, destination: &std::path::Path) -> Result<Pin> {
    let id = uuid::Uuid::now_v7().to_string();
    // Lock before the row exists, so no reader ever sees an unlocked live pin.
    let path = lock_path(store, &id)?;
    let lock = open_lock(&path)?;
    lock.lock()?;
    let row = id.clone();
    let kind = kind.to_owned();
    let destination = destination.to_string_lossy().into_owned();
    let inserted = store.write(move |transaction| {
        transaction.execute(
            "INSERT INTO maintenance_pin(id,kind,destination,created_ms) VALUES (?1,?2,?3,?4)",
            params![
                row,
                kind,
                destination,
                crate::time::epoch_millis(jiff::Timestamp::now())
            ],
        )?;
        Ok(())
    });
    if let Err(error) = inserted {
        drop(lock);
        let _ = fs::remove_file(&path);
        return Err(error);
    }
    Ok(Pin { id, lock, path })
}

/// Deliberate completion only; dropping a pin keeps its row until a later
/// housekeeping pass finds the lock free.
pub(crate) fn release(store: &Store, pin: Pin) -> Result<()> {
    let id = pin.id.clone();
    store.write(move |transaction| {
        transaction.execute("DELETE FROM maintenance_pin WHERE id=?1", [id])?;
        Ok(())
    })?;
    drop(pin.lock);
    let _ = fs::remove_file(&pin.path);
    Ok(())
}

/// Any pin blocks retention, sweeping and packing, so a backup or export whose
/// process crashed must not keep its pin forever. Migration pins are left for
/// upgrade recovery.
fn reclaim(store: &Store) -> Result<()> {
    let ids: Vec<String> = store.read(|transaction| {
        let mut statement = transaction
            .prepare("SELECT id FROM maintenance_pin WHERE kind IN ('backup','export')")?;
        let ids = statement
            .query_map([], |row| row.get(0))?
            .collect::<rusqlite::Result<_>>()?;
        Ok(ids)
    })?;
    for id in ids {
        let path = lock_path(store, &id)?;
        let Ok(lock) = open_lock(&path) else {
            continue;
        };
        if lock.try_lock().is_err() {
            continue;
        }
        let row = id.clone();
        store.write(move |transaction| {
            transaction.execute("DELETE FROM maintenance_pin WHERE id=?1", [row])?;
            Ok(())
        })?;
        tracing::warn!(operation = "sqlite.maintenance", pin = %id,
            "Released a backup or export pin left by a stopped process");
        drop(lock);
        let _ = fs::remove_file(&path);
    }
    Ok(())
}
