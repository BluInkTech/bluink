// SPDX-License-Identifier: MPL-2.0
use crate::store::{Error, Result};
use rusqlite::Transaction;

pub(crate) fn count(tx: &Transaction<'_>) -> Result<usize> {
    let count: i64 = tx.query_row("SELECT count(*) FROM open_decision", [], |row| row.get(0))?;
    usize::try_from(count).map_err(|_| Error::corrupt("Invalid decision count"))
}

pub(crate) fn open_ids(tx: &Transaction<'_>, target: Option<&str>) -> Result<Vec<String>> {
    let sql = if target.is_some() {
        "SELECT i.uuid FROM entity target
         JOIN relation r ON r.target_id=target.id AND r.kind='decision_target'
         JOIN item i ON i.id=r.source_id WHERE target.uuid=?1 ORDER BY i.uuid"
    } else {
        "SELECT i.uuid FROM open_decision d JOIN item i ON i.id=d.item_id ORDER BY i.uuid"
    };
    Ok(tx
        .prepare_cached(sql)?
        .query_map(rusqlite::params_from_iter(target), |row| row.get(0))?
        .collect::<rusqlite::Result<_>>()?)
}
