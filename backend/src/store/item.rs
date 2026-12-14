// SPDX-License-Identifier: MPL-2.0
// Copyright (c) 2023–2026 BluInk

//! Small current headers beside whole current content. Old versions live in
//! Git; each revision keeps only the digests a stale editor base is checked against.
use rusqlite::{OptionalExtension, Transaction, params};
use serde_json::{Value, json};

use crate::domain::project::{item::validate_item, named_items};

use super::{Error, Result, body};

pub(crate) enum ExpectedRevision<'a> {
    New,
    Exact(&'a str),
}

pub(crate) struct PreparedItem {
    header: Value,
    body: body::PreparedBody,
    named: Option<(String, String)>,
}

impl PreparedItem {
    /// Validate once at ingress and prepare immutable bytes outside the writer.
    pub(crate) fn new(value: &Value) -> Result<Self> {
        validate_item(value, text(value, "id")?).map_err(Error::Invalid)?;
        Self::from_validated(value.clone())
    }

    pub(super) fn from_owned(value: Value) -> Result<Self> {
        validate_item(&value, text(&value, "id")?).map_err(Error::Invalid)?;
        Self::from_validated(value)
    }

    fn from_validated(mut header: Value) -> Result<Self> {
        let fields = header
            .as_object_mut()
            .ok_or_else(|| Error::Invalid("Item must be an object.".to_owned()))?;
        let content = fields
            .remove("content")
            .ok_or_else(|| Error::Invalid("Item has no content.".to_owned()))?;
        let kind = text(&header["meta"], "type")?;
        let named = if named_items::is_named(kind) {
            Some((kind.to_owned(), text(&content, "key")?.to_owned()))
        } else {
            None
        };
        Ok(Self {
            header,
            body: body::PreparedBody::new(&content)?,
            named,
        })
    }

    /// Caller also applies projections, activity, receipts and feed before committing.
    pub(crate) fn install(
        &self,
        transaction: &Transaction<'_>,
        expected: ExpectedRevision<'_>,
    ) -> Result<i64> {
        let existing = read_header(transaction, text(&self.header, "id")?)?;
        self.install_over(transaction, expected, existing.as_ref())
    }

    /// `existing` is the current header, already read in this transaction by
    /// a caller that needs it for its own checks.
    pub(crate) fn install_over(
        &self,
        transaction: &Transaction<'_>,
        expected: ExpectedRevision<'_>,
        existing: Option<&Header>,
    ) -> Result<i64> {
        let uuid = text(&self.header, "id")?;
        check_revision(existing, expected)?;
        let id = identity(
            transaction,
            uuid,
            self.named
                .as_ref()
                .map(|(kind, key)| (kind.as_str(), key.as_str())),
        )?;
        install_header(transaction, id, &self.header)?;
        self.body.install(transaction, id)?;
        record_revision(transaction, id, &self.header, &self.body.sha256)?;
        Ok(id)
    }
}

pub(crate) struct Header {
    pub(crate) id: i64,
    pub(crate) value: Value,
}

#[cfg(test)]
pub(crate) fn edit_metadata(
    transaction: &Transaction<'_>,
    uuid: &str,
    expected: &str,
    patch: &serde_json::Map<String, Value>,
) -> Result<Header> {
    let previous = read_header(transaction, uuid)?.ok_or(Error::NotFound)?;
    edit_metadata_from(transaction, &previous, expected, patch)
}

/// A metadata edit validates and writes only the small header, never its body.
/// `previous` is the current row the caller read in this transaction.
pub(crate) fn edit_metadata_from(
    transaction: &Transaction<'_>,
    previous: &Header,
    expected: &str,
    patch: &serde_json::Map<String, Value>,
) -> Result<Header> {
    check_revision(Some(previous), ExpectedRevision::Exact(expected))?;
    let uuid = text(&previous.value, "id")?;
    let previous_kind = text(&previous.value["meta"], "type")?;
    if previous_kind == "conflict" {
        return Err(Error::Invalid(
            "Decisions must be changed through resolution.".to_owned(),
        ));
    }
    let mut metadata = previous.value["meta"]
        .as_object()
        .cloned()
        .ok_or_else(|| Error::Invalid("Item has invalid metadata.".to_owned()))?;
    metadata.extend(
        patch
            .iter()
            .map(|(key, value)| (key.clone(), value.clone())),
    );
    if metadata.get("type").and_then(Value::as_str) != Some(previous_kind) {
        return Err(Error::Invalid(
            "An item's type cannot be changed.".to_owned(),
        ));
    }
    serde_json::from_value::<crate::domain::project::types::ItemState>(
        metadata.get("state").cloned().unwrap_or(Value::Null),
    )?;
    crate::domain::project::item::validate_metadata(&metadata, uuid).map_err(Error::Invalid)?;
    let mut header = Header {
        id: previous.id,
        value: previous.value.clone(),
    };
    header.value["meta"] = Value::Object(metadata);
    header.value["revision"] = json!(uuid::Uuid::now_v7().to_string());
    header.value["modifiedAt"] = json!(crate::time::format_millis(jiff::Timestamp::now()));
    install_header(transaction, header.id, &header.value)?;
    let content = body::read_sha256(transaction, header.id)?;
    record_revision(transaction, header.id, &header.value, &content)?;
    Ok(header)
}

/// The portable attachment paths an item owns, which leave with it on deletion.
pub(crate) fn owned_asset_paths(transaction: &Transaction<'_>, id: i64) -> Result<Vec<String>> {
    let mut statement = transaction
        .prepare_cached("SELECT path FROM asset_path WHERE owner_id=?1 ORDER BY path")?;
    let paths = statement
        .query_map([id], |row| row.get(0))?
        .collect::<rusqlite::Result<_>>()?;
    Ok(paths)
}

pub(crate) fn read_header(transaction: &Transaction<'_>, uuid: &str) -> Result<Option<Header>> {
    let row = transaction
        .prepare_cached("SELECT id,header_json FROM item WHERE uuid = ?1")?
        .query_row([uuid], |row| {
            Ok((row.get::<_, i64>(0)?, row.get::<_, String>(1)?))
        })
        .optional()?;
    row.map(|(id, value)| {
        Ok(Header {
            id,
            value: serde_json::from_str(&value)?,
        })
    })
    .transpose()
}

pub(crate) fn read(
    transaction: &Transaction<'_>,
    uuid: &str,
    with_content: bool,
) -> Result<Option<Value>> {
    read_header(transaction, uuid)?
        .map(|header| assemble(transaction, header.value, header.id, with_content))
        .transpose()
}

pub(super) fn assemble(
    transaction: &Transaction<'_>,
    mut header: Value,
    item: i64,
    with_content: bool,
) -> Result<Value> {
    if with_content {
        header["content"] = body::read(transaction, item)?;
    }
    Ok(header)
}

/// The local row for an item ID. A named item (a label, property or snippet)
/// also records its key; anything else, tags included, has none, and SQLite's
/// `UNIQUE(named_kind, named_key)` lets any number of such rows leave both NULL.
/// Every item ID records its portable bucket, which groups its edge files.
pub(crate) fn identity(
    transaction: &Transaction<'_>,
    uuid: &str,
    named: Option<(&str, &str)>,
) -> Result<i64> {
    let (kind, key) = named.map_or((None, None), |(kind, key)| (Some(kind), Some(key)));
    let bucket = crate::domain::project::identity::ItemId::try_from(uuid)
        .ok()
        .map(|id| id.bucket());
    transaction
        .prepare_cached("INSERT INTO entity(uuid,named_kind,named_key,bucket) VALUES (?1,?2,?3,?4) ON CONFLICT(uuid) DO NOTHING")?
        .execute(params![uuid, kind, key, bucket])?;
    if let Some((kind, key)) = named {
        transaction
            .prepare_cached(
                "UPDATE entity SET named_kind=?2,named_key=?3 WHERE uuid=?1 AND named_kind IS NULL",
            )?
            .execute(params![uuid, kind, key])?;
    }
    let (id, stored_kind, stored_key): (i64, Option<String>, Option<String>) = transaction
        .prepare_cached("SELECT id,named_kind,named_key FROM entity WHERE uuid=?1")?
        .query_row([uuid], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)))?;
    if named.is_some() && (stored_kind.as_deref() != kind || stored_key.as_deref() != key) {
        return Err(Error::Invalid("Named item identity changed.".to_owned()));
    }
    Ok(id)
}

pub(crate) fn check_revision(
    existing: Option<&Header>,
    expected: ExpectedRevision<'_>,
) -> Result<()> {
    match (existing, expected) {
        (None, ExpectedRevision::New) => Ok(()),
        (Some(header), ExpectedRevision::Exact(revision))
            if header.value["revision"].as_str() == Some(revision) =>
        {
            Ok(())
        }
        (None, ExpectedRevision::Exact(_)) => Err(Error::NotFound),
        _ => Err(Error::RevisionConflict),
    }
}

/// The digests of what a revision's editor holds: metadata and content. Tags
/// are edges beside the item, not part of its revision.
pub(crate) fn header_sha256(meta: &Value) -> Result<String> {
    body::sha256(&json!({ "meta": meta }))
}

/// Record the digests of the revision just installed for `id`.
pub(crate) fn record_revision(
    transaction: &Transaction<'_>,
    id: i64,
    header: &Value,
    content_sha256: &str,
) -> Result<()> {
    transaction
        .prepare_cached(
            "INSERT OR REPLACE INTO revision_hash(item_id,revision_uuid,header_sha256,content_sha256,recorded_ms)
             VALUES (?1,?2,?3,?4,?5)",
        )?
        .execute(params![
            id,
            text(header, "revision")?,
            header_sha256(&header["meta"])?,
            content_sha256,
            crate::time::epoch_millis(jiff::Timestamp::now())
        ])?;
    Ok(())
}

/// Whether `base` (metadata and content) is exactly what revision
/// `revision` of item `id` held. False when that revision's digests expired.
pub(crate) fn base_matches(
    transaction: &Transaction<'_>,
    id: i64,
    revision: &str,
    base: &Value,
) -> Result<bool> {
    let recorded: Option<(String, String)> = transaction
        .prepare_cached(
            "SELECT header_sha256,content_sha256 FROM revision_hash WHERE item_id=?1 AND revision_uuid=?2",
        )?
        .query_row(params![id, revision], |row| Ok((row.get(0)?, row.get(1)?)))
        .optional()?;
    let Some((header, content)) = recorded else {
        return Ok(false);
    };
    Ok(header == header_sha256(&base["meta"])? && content == body::sha256(&base["content"])?)
}

pub(crate) fn install_header(transaction: &Transaction<'_>, id: i64, header: &Value) -> Result<()> {
    let (title, created, modified) = header_keys(header)?;
    transaction
        .prepare_cached(
            "INSERT INTO item(id,header_json,title_sort,created_ms,modified_ms) VALUES (?1,?2,?3,?4,?5)
             ON CONFLICT(id) DO UPDATE SET header_json=excluded.header_json,title_sort=excluded.title_sort,created_ms=excluded.created_ms,modified_ms=excluded.modified_ms",
        )?
        .execute(params![id, serde_json::to_string(header)?, title, created, modified])?;
    Ok(())
}

pub(super) fn header_keys(header: &Value) -> Result<(String, i64, i64)> {
    let title = super::normalize::sort_key(header["meta"]["title"].as_str().unwrap_or_default());
    Ok((
        title,
        instant(header, "createdAt")?,
        instant(header, "modifiedAt")?,
    ))
}

fn instant(value: &Value, key: &str) -> Result<i64> {
    crate::time::parse_instant_millis(text(value, key)?).map_err(Error::Invalid)
}

fn text<'a>(value: &'a Value, key: &str) -> Result<&'a str> {
    value
        .get(key)
        .and_then(Value::as_str)
        .ok_or_else(|| Error::Invalid(format!("Item has no {key}.")))
}
