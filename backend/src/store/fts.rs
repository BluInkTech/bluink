// SPDX-License-Identifier: MPL-2.0
// Copyright (c) 2023–2026 BluInk

//! Independent title/body occurrences in one index. Changing a title never
//! retrieves or tokenizes unchanged author content. Queries join by rowid / 2.
//!
//! `item_projection.analyzed_text_hash` is the digest of the body text now in
//! the index, so a save that leaves the text as it was writes no body postings.
use super::{Error, Result, normalize};
use rusqlite::{OptionalExtension, Transaction, params};
use sha2::{Digest, Sha256};

#[cfg(test)]
mod tests;

pub(crate) struct Prepared {
    title: String,
    body: String,
    body_hash: String,
}

impl Prepared {
    /// Normalize before entering the bounded writer queue.
    pub(crate) fn new(document: &crate::store::projections::document::SearchDocument) -> Self {
        Self::of(&document.title, &document.body)
    }

    fn of(title: &str, body: &str) -> Self {
        let body = normalize::fts_text(body);
        Self {
            title: normalize::fts_text(title),
            body_hash: crate::versioning::checkpoints::digest_hex(&Sha256::digest(&body)),
            body,
        }
    }

    /// Index the item, whose projection row its caller has already written.
    pub(crate) fn install(&self, tx: &Transaction<'_>, item: i64) -> Result<()> {
        let row = title_row(item)?;
        let indexed: Option<String> = tx
            .prepare_cached("SELECT analyzed_text_hash FROM item_projection WHERE item_id=?1")?
            .query_row([item], |row| row.get(0))
            .optional()?;
        if indexed.as_deref() == Some(self.body_hash.as_str()) {
            tx.prepare_cached("DELETE FROM item_fts WHERE rowid=?1")?
                .execute([row])?;
            tx.prepare_cached("INSERT INTO item_fts(rowid,title,body) VALUES(?1,?2,'')")?
                .execute(params![row, self.title])?;
            return Ok(());
        }
        remove(tx, item)?;
        tx.prepare_cached("INSERT INTO item_fts(rowid,title,body) VALUES(?1,?2,''),(?3,'',?4)")?
            .execute(params![row, self.title, row + 1, self.body])?;
        let recorded = tx
            .prepare_cached("UPDATE item_projection SET analyzed_text_hash=?2 WHERE item_id=?1")?
            .execute(params![item, self.body_hash])?;
        if recorded == 1 {
            Ok(())
        } else {
            Err(Error::Invalid(
                "Item was indexed for search before its projection was written.".into(),
            ))
        }
    }
}

fn title_row(item: i64) -> Result<i64> {
    item.checked_mul(2)
        .filter(|row| *row > 0 && *row < i64::MAX)
        .ok_or_else(|| Error::Invalid("Item ID exceeds the search occurrence range.".into()))
}

pub(crate) fn update_title(tx: &Transaction<'_>, item: i64, title: &str) -> Result<()> {
    let row = title_row(item)?;
    tx.execute("DELETE FROM item_fts WHERE rowid=?1", [row])?;
    tx.execute(
        "INSERT INTO item_fts(rowid,title,body) VALUES(?1,?2,'')",
        params![row, normalize::fts_text(title)],
    )?;
    Ok(())
}

#[cfg(test)]
pub(crate) fn update_body(tx: &Transaction<'_>, item: i64, body: &str) -> Result<()> {
    let prepared = normalize::fts_text(body);
    let row = title_row(item)? + 1;
    tx.execute("DELETE FROM item_fts WHERE rowid=?1", [row])?;
    tx.execute(
        "INSERT INTO item_fts(rowid,title,body) VALUES(?1,'',?2)",
        params![row, prepared],
    )?;
    Ok(())
}

pub(crate) fn remove(tx: &Transaction<'_>, item: i64) -> Result<()> {
    let row = title_row(item)?;
    tx.prepare_cached("DELETE FROM item_fts WHERE rowid IN (?1,?2)")?
        .execute(params![row, row + 1])?;
    Ok(())
}
