// SPDX-License-Identifier: MPL-2.0
// Copyright (c) 2023–2026 BluInk

//! Membership edges. A note's tags are canonical `relation` rows of kind
//! `tag`, written by the bounded writer beside items but never part of an item
//! or its revision. Git keeps each source bucket's edges as one edge file,
//! `relations/tag/<bucket>.tsv`, captured from these rows at a checkpoint.
use std::collections::{BTreeMap, BTreeSet};

use rusqlite::{Transaction, params};
use serde_json::{Value, json};

use crate::domain::project::{
    edge_files::{self, Edge},
    identity::ItemId,
    types::ItemType,
};

use super::{
    Error, Result, Store,
    changes::{self, ChangeDomain, ChangeOperation},
    git, item,
};

pub(crate) const TAG: &str = edge_files::TAG;

/// The items that may carry tags.
const TAGGED_TYPES: [&str; 2] = ["page", "template"];

/// A source's targets of one kind, by ID, sorted.
pub(crate) fn targets(
    transaction: &Transaction<'_>,
    source: i64,
    kind: &str,
) -> Result<Vec<String>> {
    let mut statement = transaction.prepare_cached(
        "SELECT e.uuid FROM relation r JOIN entity e ON e.id=r.target_id
         WHERE r.source_id=?1 AND r.kind=?2 ORDER BY e.uuid",
    )?;
    let values = statement
        .query_map(params![source, kind], |row| row.get(0))?
        .collect::<rusqlite::Result<_>>()?;
    Ok(values)
}

/// The tags on the item with this ID, sorted; none when it does not exist.
pub(crate) fn tags_of(transaction: &Transaction<'_>, uuid: &str) -> Result<Vec<String>> {
    let mut statement = transaction.prepare_cached(
        "SELECT t.uuid FROM entity s JOIN relation r ON r.source_id=s.id AND r.kind='tag'
         JOIN entity t ON t.id=r.target_id WHERE s.uuid=?1 ORDER BY t.uuid",
    )?;
    let values = statement
        .query_map([uuid], |row| row.get(0))?
        .collect::<rusqlite::Result<_>>()?;
    Ok(values)
}

/// A read for display: the item with its tags beside it, as `PublicItem.tags`
/// carries them. Canonical and portable values never hold them.
pub(crate) fn with_tags(transaction: &Transaction<'_>, mut value: Value) -> Result<Value> {
    let id = value["id"]
        .as_str()
        .ok_or_else(|| Error::corrupt("Item has no ID."))?;
    let tags = tags_of(transaction, id)?;
    if !tags.is_empty() {
        value["tags"] = json!(tags);
    }
    Ok(value)
}

/// `item::read` with the item's tags, for responses and publications.
pub(crate) fn read_with_tags(
    transaction: &Transaction<'_>,
    uuid: &str,
    with_content: bool,
) -> Result<Option<Value>> {
    item::read(transaction, uuid, with_content)?
        .map(|value| with_tags(transaction, value))
        .transpose()
}

/// Requested tag IDs as stored: lowercase item IDs, sorted, without repeats.
pub(crate) fn normalize(mut tags: Vec<String>) -> Result<Vec<String>> {
    for tag in &tags {
        ItemId::try_from(tag.as_str()).map_err(Error::Invalid)?;
        if tag.bytes().any(|byte| byte.is_ascii_uppercase()) {
            return Err(Error::Invalid("Unknown tag.".to_owned()));
        }
    }
    tags.sort_unstable();
    tags.dedup();
    Ok(tags)
}

/// Replace the tag edges of the item `source` (whose ID is `uuid`) with
/// `tags`, already normalized. A local write may only add active tags; tags
/// already on the item stay as references, as merging can leave one without
/// a record. Returns whether anything changed. The caller publishes the change
/// and marks the edge file dirty with `mark_dirty`.
pub(crate) fn replace_tags(
    transaction: &Transaction<'_>,
    source: i64,
    uuid: &str,
    tags: &[String],
) -> Result<bool> {
    let current = targets(transaction, source, TAG)?;
    if current == tags {
        return Ok(false);
    }
    if uuid.bytes().any(|byte| byte.is_ascii_uppercase()) {
        return Err(Error::Invalid(
            "Only items with lowercase IDs can be tagged.".to_owned(),
        ));
    }
    let mut active = transaction.prepare_cached(
        "SELECT EXISTS(SELECT 1 FROM item WHERE uuid=?1 AND type='tag' AND state='active')",
    )?;
    for tag in tags.iter().filter(|tag| !current.contains(tag)) {
        if !active.query_row([tag], |row| row.get::<_, bool>(0))? {
            return Err(Error::Invalid("Unknown tag.".to_owned()));
        }
    }
    transaction
        .prepare_cached("DELETE FROM relation WHERE source_id=?1 AND kind='tag'")?
        .execute([source])?;
    let mut insert = transaction.prepare_cached(
        "INSERT INTO relation(source_id,kind,target_id) VALUES (?1,'tag',?2) ON CONFLICT DO NOTHING",
    )?;
    for tag in tags {
        insert.execute(params![source, item::identity(transaction, tag, None)?])?;
    }
    Ok(true)
}

/// Whether the item `source` has any tag edges.
pub(crate) fn has_tags(transaction: &Transaction<'_>, source: i64) -> Result<bool> {
    Ok(transaction
        .prepare_cached("SELECT EXISTS(SELECT 1 FROM relation WHERE source_id=?1 AND kind='tag')")?
        .query_row([source], |row| row.get(0))?)
}

/// Mark the edge file holding the tags of the item with this ID for the next
/// checkpoint, in the transaction that changed them.
pub(crate) fn mark_dirty(transaction: &Transaction<'_>, uuid: &str, generation: i64) -> Result<()> {
    let path = edge_files::path_for(TAG, &ItemId::try_from(uuid).map_err(Error::Invalid)?);
    git::mark_relation(transaction, &path, generation)
}

/// Replace a note's or template's tags in one write, without a new revision
/// of the item. Returns the tags it then has.
pub(crate) fn set_item_tags(store: &Store, id: &str, tags: Vec<String>) -> Result<Vec<String>> {
    ItemId::try_from(id).map_err(Error::Invalid)?;
    let tags = normalize(tags)?;
    let id = id.to_owned();
    store.write(move |transaction| {
        let header = item::read_header(transaction, &id)?.ok_or(Error::NotFound)?;
        let kind = header.value["meta"]["type"].as_str().unwrap_or_default();
        if !TAGGED_TYPES.contains(&kind) {
            return Err(Error::Invalid(
                "Only notes and templates have tags.".to_owned(),
            ));
        }
        if replace_tags(transaction, header.id, &id, &tags)? {
            let item_type: ItemType = serde_json::from_value(header.value["meta"]["type"].clone())?;
            let generation = changes::publish(
                transaction,
                &BTreeSet::from([ChangeDomain::Items]),
                &[changes::Change {
                    id: &id,
                    item_type,
                    operation: ChangeOperation::Upsert,
                    revision: None,
                }],
            )?;
            mark_dirty(transaction, &id, generation)?;
        }
        Ok(tags)
    })
}

fn lowercase(value: String) -> Result<String> {
    if value.bytes().any(|byte| byte.is_ascii_uppercase()) {
        return Err(Error::corrupt(format!(
            "Edge endpoint {value} is not a lowercase item ID."
        )));
    }
    Ok(value)
}

/// One bucket's edges of `kind`, as its edge file holds them.
pub(crate) fn bucket(
    transaction: &Transaction<'_>,
    kind: &str,
    bucket: &str,
) -> Result<BTreeSet<Edge>> {
    let mut statement = transaction.prepare_cached(
        "SELECT s.uuid,t.uuid FROM entity s INDEXED BY entity_by_bucket
         JOIN relation r ON r.source_id=s.id AND r.kind=?2
         JOIN entity t ON t.id=r.target_id WHERE s.bucket=?1",
    )?;
    let mut rows = statement.query(params![bucket, kind])?;
    let mut edges = BTreeSet::new();
    while let Some(row) = rows.next()? {
        edges.insert((lowercase(row.get(0)?)?, lowercase(row.get(1)?)?));
    }
    Ok(edges)
}

/// The bytes of the edge file at `path`, or `None` when its bucket has no
/// edges and the file is removed.
pub(crate) fn capture(transaction: &Transaction<'_>, path: &str) -> Result<Option<Vec<u8>>> {
    let (kind, name) = edge_files::parse_path(path)
        .ok_or_else(|| Error::Invalid("Not an edge file path.".to_owned()))?;
    let edges = bucket(transaction, kind, &name)?;
    Ok((!edges.is_empty()).then(|| edge_files::encode(&edges)))
}

/// Every edge of `kind`, by bucket, for a portable export.
pub(crate) fn all(
    transaction: &Transaction<'_>,
    kind: &str,
) -> Result<BTreeMap<String, BTreeSet<Edge>>> {
    let mut statement = transaction.prepare_cached(
        "SELECT s.uuid,t.uuid FROM relation r JOIN entity s ON s.id=r.source_id
         JOIN entity t ON t.id=r.target_id WHERE r.kind=?1",
    )?;
    let mut rows = statement.query([kind])?;
    let mut buckets: BTreeMap<String, BTreeSet<Edge>> = BTreeMap::new();
    while let Some(row) = rows.next()? {
        let source = lowercase(row.get(0)?)?;
        let target = lowercase(row.get(1)?)?;
        let name = ItemId::try_from(source.as_str())
            .map_err(Error::corrupt)?
            .bucket();
        buckets.entry(name).or_default().insert((source, target));
    }
    Ok(buckets)
}

/// Replace the edges of the edge file at `path` with an incoming file's, read
/// with `edge_files::decode`; `None` removes them all. Endpoints without an
/// item keep an identity as references, as other references do.
pub(crate) fn install(
    transaction: &Transaction<'_>,
    path: &str,
    edges: Option<&BTreeSet<Edge>>,
) -> Result<()> {
    let (kind, name) = edge_files::parse_path(path)
        .ok_or_else(|| Error::Invalid("Not an edge file path.".to_owned()))?;
    transaction
        .prepare_cached(
            "DELETE FROM relation WHERE kind=?1 AND source_id IN
             (SELECT id FROM entity INDEXED BY entity_by_bucket WHERE bucket=?2)",
        )?
        .execute(params![kind, name])?;
    let mut insert = transaction.prepare_cached(
        "INSERT INTO relation(source_id,kind,target_id) VALUES (?1,?2,?3) ON CONFLICT DO NOTHING",
    )?;
    for (source, target) in edges.into_iter().flatten() {
        if ItemId::try_from(source.as_str())
            .map_err(Error::Invalid)?
            .bucket()
            != name
        {
            return Err(Error::Invalid(
                "An edge belongs to another edge file.".to_owned(),
            ));
        }
        insert.execute(params![
            item::identity(transaction, source, None)?,
            kind,
            item::identity(transaction, target, None)?
        ])?;
    }
    Ok(())
}

/// Give the item with this ID these tags as references, unchecked, as an
/// import or merge can leave them.
#[cfg(test)]
pub(crate) fn put_tags(transaction: &Transaction<'_>, uuid: &str, tags: &[&str]) -> Result<()> {
    let source = item::identity(transaction, uuid, None)?;
    for tag in tags {
        transaction.execute(
            "INSERT INTO relation(source_id,kind,target_id) VALUES (?1,'tag',?2)",
            params![source, item::identity(transaction, tag, None)?],
        )?;
    }
    Ok(())
}

#[cfg(test)]
mod tests;
