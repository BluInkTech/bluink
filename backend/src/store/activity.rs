// SPDX-License-Identifier: MPL-2.0
// Copyright (c) 2023–2026 BluInk

//! Writing activity stays pending on this device until a checkpoint seals it
//! into an immutable `stats/` record, which Git carries to every device.
//! `activity_daily` is every installed record plus the pending rows, so devices
//! at the same checkpoint show the same statistics.
use rusqlite::{OptionalExtension, Transaction, params};
use serde_json::Value;

use crate::domain::project::activity::{self, StatsRow, Totals};

use super::{Error, Result, item};

/// One row per note and day with a recorded completion, including reopened tasks.
pub(super) const COMPLETED_NOTE_DAYS: &str =
    "SELECT page_id,day FROM activity_daily WHERE tasks_completed>0";

/// Call in the transaction installing the accepted revision `next`.
pub(crate) fn record_write(
    transaction: &Transaction<'_>,
    previous: Option<&Value>,
    next: &Value,
    day: &str,
) -> Result<()> {
    for credited in activity::contributions(previous, next, day).map_err(Error::Invalid)? {
        let page = item::identity(transaction, &credited.page_id, None)?;
        add(
            transaction,
            "activity_pending",
            &credited.day,
            page,
            &credited.totals,
            1,
        )?;
        add(
            transaction,
            "activity_daily",
            &credited.day,
            page,
            &credited.totals,
            1,
        )?;
    }
    Ok(())
}

/// Move the pending rows into a new record at a fresh path, marked dirty for the
/// checkpoint about to run. `None` when nothing is pending.
pub(crate) fn seal(transaction: &Transaction<'_>, now: jiff::Timestamp) -> Result<Option<String>> {
    let rows = transaction
        .prepare_cached(
            "SELECT a.day,e.uuid,a.words_added,a.words_deleted,a.editing_events,a.tasks_completed
             FROM activity_pending a JOIN entity e ON e.id=a.page_id ORDER BY a.day,e.uuid",
        )?
        .query_map([], |row| {
            Ok(StatsRow {
                day: row.get(0)?,
                page: row.get(1)?,
                totals: Totals {
                    words_added: row.get(2)?,
                    words_deleted: row.get(3)?,
                    editing_events: row.get(4)?,
                    tasks_completed: row.get(5)?,
                },
            })
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    if rows.is_empty() {
        return Ok(None);
    }
    // The record's rows replace the pending ones in the daily totals.
    for row in &rows {
        let page = item::identity(transaction, &row.page, None)?;
        add(
            transaction,
            "activity_daily",
            &row.day,
            page,
            &row.totals,
            -1,
        )?;
    }
    transaction.execute("DELETE FROM activity_pending", [])?;
    let id = uuid::Uuid::now_v7().to_string();
    let path = activity::stats_path(now, &id);
    let record = activity::stats_record(rows).map_err(Error::Invalid)?;
    let generation: i64 = transaction.query_row(
        "SELECT generation FROM project_state WHERE singleton=1",
        [],
        |row| row.get(0),
    )?;
    super::git::put_record(transaction, &path, &record, &id, generation)?;
    Ok(Some(path))
}

/// Records never change once written: installing the same one again does
/// nothing, and a different record at an installed path is refused. Returns
/// whether the record is new.
pub(crate) fn install(transaction: &Transaction<'_>, path: &str, record: &Value) -> Result<bool> {
    let rows = activity::parse_stats_record(record).map_err(Error::Invalid)?;
    let existing: Option<String> = transaction
        .query_row(
            "SELECT canonical_json FROM project_record WHERE path=?1",
            [path],
            |row| row.get(0),
        )
        .optional()?;
    if let Some(existing) = existing {
        if serde_json::from_str::<Value>(&existing)? == *record {
            return Ok(false);
        }
        return Err(Error::Invalid(
            "A statistics record cannot change once written.".to_owned(),
        ));
    }
    for row in &rows {
        let page = item::identity(transaction, &row.page, None)?;
        add(
            transaction,
            "activity_daily",
            &row.day,
            page,
            &row.totals,
            1,
        )?;
    }
    Ok(true)
}

fn add(
    transaction: &Transaction<'_>,
    table: &str,
    day: &str,
    page: i64,
    totals: &Totals,
    sign: i64,
) -> Result<()> {
    let counts = params![
        day,
        page,
        totals.words_added,
        totals.words_deleted,
        totals.editing_events,
        totals.tasks_completed
    ];
    if sign > 0 {
        transaction.execute(
            &format!(
                "INSERT INTO {table}(day,page_id,words_added,words_deleted,editing_events,tasks_completed)
                 VALUES (?1,?2,?3,?4,?5,?6) ON CONFLICT(day,page_id) DO UPDATE SET
                 words_added=words_added+excluded.words_added,words_deleted=words_deleted+excluded.words_deleted,
                 editing_events=editing_events+excluded.editing_events,tasks_completed=tasks_completed+excluded.tasks_completed"
            ),
            counts,
        )?;
    } else {
        // An upsert would check the negative insert row before its conflict.
        let updated = transaction.execute(
            &format!(
                "UPDATE {table} SET words_added=words_added-?3,words_deleted=words_deleted-?4,
                 editing_events=editing_events-?5,tasks_completed=tasks_completed-?6
                 WHERE day=?1 AND page_id=?2"
            ),
            counts,
        )?;
        if updated != 1 {
            return Err(Error::corrupt("Activity totals are missing sealed rows."));
        }
        transaction.execute(
            &format!(
                "DELETE FROM {table} WHERE day=?1 AND page_id=?2 AND words_added=0 AND words_deleted=0
                 AND editing_events=0 AND tasks_completed=0"
            ),
            params![day, page],
        )?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    const PAGE: &str = "01a0e2a0-0000-7000-8000-000000000001";

    fn totals(tx: &Transaction<'_>, table: &str) -> Vec<Value> {
        tx.prepare(&format!(
            "SELECT json_array(day,words_added,words_deleted,editing_events,tasks_completed) FROM {table} ORDER BY day"
        ))
        .unwrap()
        .query_map([], |row| row.get::<_, String>(0))
        .unwrap()
        .map(|row| serde_json::from_str(&row.unwrap()).unwrap())
        .collect()
    }

    fn page(words: i64, hash: &str) -> Value {
        json!({"id":PAGE,"meta":{"type":"page"},"analytics":{"current":{"wordCount":words,"contentHash":hash}}})
    }

    #[test]
    fn sealing_moves_pending_writing_into_one_immutable_record() {
        let directory = tempfile::tempdir().unwrap();
        let store = super::super::Store::create(directory.path(), uuid::Uuid::now_v7()).unwrap();
        store
            .write(|tx| {
                let now = jiff::Timestamp::now();
                assert_eq!(seal(tx, now)?, None);
                record_write(tx, None, &page(7, "a"), "2026-11-08")?;
                record_write(tx, Some(&page(7, "a")), &page(4, "b"), "2026-11-09")?;
                let daily = totals(tx, "activity_daily");
                assert_eq!(totals(tx, "activity_pending"), daily);
                let path = seal(tx, now)?.unwrap();
                assert!(activity::is_stats_path(&path));
                assert_eq!(totals(tx, "activity_pending"), [] as [Value; 0]);
                assert_eq!(totals(tx, "activity_daily"), daily);
                let dirty: bool = tx.query_row(
                    "SELECT EXISTS(SELECT 1 FROM dirty_path WHERE path=?1)",
                    [&path],
                    |row| row.get(0),
                )?;
                assert!(dirty);
                // The same record again changes nothing; a different one at
                // that path is refused.
                let stored: String = tx.query_row(
                    "SELECT canonical_json FROM project_record WHERE path=?1",
                    [&path],
                    |row| row.get(0),
                )?;
                let record: Value = serde_json::from_str(&stored)?;
                let revision = uuid::Uuid::now_v7().to_string();
                super::super::git::put_record(tx, &path, &record, &revision, 1)?;
                assert_eq!(totals(tx, "activity_daily"), daily);
                let mut changed = record;
                changed["activity"][0]["wordsAdded"] = json!(8);
                assert!(super::super::git::put_record(tx, &path, &changed, &revision, 1).is_err());
                // Another device's record adds to the same day.
                let other = format!("stats/2026/11/09/{}.json", uuid::Uuid::now_v7());
                let foreign = activity::stats_record(vec![StatsRow {
                    day: "2026-11-09".to_owned(),
                    page: PAGE.to_owned(),
                    totals: Totals {
                        words_added: 2,
                        editing_events: 1,
                        ..Totals::default()
                    },
                }])
                .unwrap();
                super::super::git::put_record(tx, &other, &foreign, &revision, 1)?;
                assert_eq!(
                    totals(tx, "activity_daily"),
                    [
                        json!(["2026-11-08", 7, 0, 1, 0]),
                        json!(["2026-11-09", 2, 3, 2, 0])
                    ]
                );
                Ok(())
            })
            .unwrap();
    }
}
