// SPDX-License-Identifier: MPL-2.0
// Copyright (c) 2023–2026 BluInk

//! Each item's current content, one row replaced whole on every content save.
//! Old versions live in Git; a stale editor save brings its own base.
use rusqlite::{OptionalExtension, Transaction, params};
use serde_json::Value;
use sha2::{Digest, Sha256};

use crate::domain::project::canonical_json;

use super::{Error, Result};

pub(crate) struct PreparedBody {
    content: String,
    pub(crate) sha256: String,
}

impl PreparedBody {
    /// Called after domain validation, outside the writer's critical section.
    pub(crate) fn new(content: &Value) -> Result<Self> {
        Ok(Self {
            content: serde_json::to_string(content)?,
            sha256: sha256(content)?,
        })
    }

    /// Replace the item's content unless it is already exactly this content.
    pub(crate) fn install(&self, transaction: &Transaction<'_>, item: i64) -> Result<()> {
        transaction
            .prepare_cached(
                "INSERT INTO item_body(item_id,content_json,content_sha256) VALUES (?1,?2,?3)
                 ON CONFLICT(item_id) DO UPDATE SET content_json=excluded.content_json,
                 content_sha256=excluded.content_sha256 WHERE content_sha256<>excluded.content_sha256",
            )?
            .execute(params![item, self.content, self.sha256])?;
        Ok(())
    }
}

/// The digest of content as stored and as the editor holds it: canonical
/// JSON, so key order and formatting never matter.
pub(crate) fn sha256(value: &Value) -> Result<String> {
    Ok(crate::versioning::checkpoints::digest_hex(&Sha256::digest(
        canonical_json::compact(value)?,
    )))
}

pub(crate) fn read(transaction: &Transaction<'_>, item: i64) -> Result<Value> {
    let content: String = transaction
        .prepare_cached("SELECT content_json FROM item_body WHERE item_id=?1")?
        .query_row([item], |row| row.get(0))
        .optional()?
        .ok_or_else(|| Error::corrupt("An item has no content."))?;
    Ok(serde_json::from_str(&content)?)
}

/// The current content digest, recorded again when only the header changes.
pub(crate) fn read_sha256(transaction: &Transaction<'_>, item: i64) -> Result<String> {
    transaction
        .prepare_cached("SELECT content_sha256 FROM item_body WHERE item_id=?1")?
        .query_row([item], |row| row.get(0))
        .optional()?
        .ok_or_else(|| Error::corrupt("An item has no content."))
}
