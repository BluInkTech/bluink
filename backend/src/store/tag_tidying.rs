// SPDX-License-Identifier: MPL-2.0
// Copyright (c) 2023–2026 BluInk

//! Tidying tags from the catalogue and the edge store: suggestions read from
//! one snapshot, merging two tags in one write, and tags suggested for a note
//! from the notes most like it in the full-text index.
use std::collections::{BTreeSet, HashMap, HashSet};

use rusqlite::{Transaction, params};
use serde::Serialize;

use crate::domain::project::{
    edge_files,
    identity::ItemId,
    tag_tidying::{self, NoteReference, TagTidying, TagUsage, UsedOnce},
    types::ItemType,
};

use super::{
    Error, Result, Store,
    changes::{self, ChangeDomain, ChangeOperation},
    edges, git, item, mutations, normalize, projections,
};

/// At most this many tags used once are listed; the total says how many.
const MAX_USED_ONCE: usize = 200;

/// Active tags by entity ID, with their usage on active notes, and each
/// active note's tags as indexes into those tags, by note entity ID.
struct Usage {
    tags: Vec<TagUsage>,
    notes: Vec<Vec<u32>>,
    note_ids: Vec<i64>,
    active_notes: usize,
}

fn usage(tx: &Transaction<'_>) -> Result<Usage> {
    let mut tags = Vec::new();
    let mut index: HashMap<i64, u32> = HashMap::new();
    let mut statement = tx.prepare_cached(
        "SELECT id,uuid,title FROM item INDEXED BY item_tag_names
         WHERE type='tag' AND state='active' ORDER BY title_sort,uuid",
    )?;
    let mut rows = statement.query([])?;
    while let Some(row) = rows.next()? {
        let position = u32::try_from(tags.len()).map_err(|_| Error::corrupt("Too many tags."))?;
        index.insert(row.get(0)?, position);
        tags.push(TagUsage {
            id: row.get(1)?,
            name: row.get(2)?,
            count: 0,
        });
    }
    // The active notes from the title index, then every tag edge in one pass
    // of the relation table's key, in source order, kept for those notes.
    let active: HashSet<i64> = tx
        .prepare_cached(
            "SELECT id FROM item INDEXED BY item_by_title WHERE type='page' AND state='active'",
        )?
        .query_map([], |row| row.get(0))?
        .collect::<rusqlite::Result<_>>()?;
    let mut statement = tx.prepare_cached(
        "SELECT source_id,target_id FROM relation WHERE kind='tag' ORDER BY source_id",
    )?;
    let mut rows = statement.query([])?;
    let mut notes: Vec<Vec<u32>> = Vec::new();
    let mut note_ids = Vec::new();
    while let Some(row) = rows.next()? {
        let source: i64 = row.get(0)?;
        if !active.contains(&source) {
            continue;
        }
        let Some(tag) = index.get(&row.get::<_, i64>(1)?) else {
            continue;
        };
        if note_ids.last() != Some(&source) {
            note_ids.push(source);
            notes.push(Vec::new());
        }
        if let Some(note) = notes.last_mut() {
            note.push(*tag);
        }
        tags[*tag as usize].count += 1;
    }
    Ok(Usage {
        tags,
        notes,
        note_ids,
        active_notes: active.len(),
    })
}

/// Every tidying suggestion, from one read snapshot.
pub(crate) fn read(tx: &Transaction<'_>) -> Result<TagTidying> {
    let usage = usage(tx)?;
    let mut merges = tag_tidying::merges(&usage.tags, &usage.notes);
    let merges_total = merges.len();
    merges.truncate(tag_tidying::MAX_MERGES);
    let once = tag_tidying::used_once(&usage.tags, &usage.notes);
    let mut title = tx.prepare_cached("SELECT uuid,title FROM item WHERE id=?1")?;
    let mut used_once = Vec::new();
    for (tag, note) in once.iter().take(MAX_USED_ONCE) {
        let (id, title): (String, String) = title.query_row([usage.note_ids[*note]], |row| {
            Ok((row.get(0)?, row.get(1)?))
        })?;
        used_once.push(UsedOnce {
            tag: usage.tags[*tag].clone(),
            note: NoteReference { id, title },
        });
    }
    Ok(TagTidying {
        merges,
        merges_total,
        used_once,
        used_once_total: once.len(),
        on_nearly_everything: tag_tidying::nearly_everything(&usage.tags, usage.active_notes),
        notes: usage.active_notes,
    })
}

/// What merging two tags changed.
#[derive(Debug, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
#[cfg_attr(test, derive(ts_rs::TS))]
pub(crate) struct MergedTags {
    /// The items, notes or templates, that had the merged tag.
    pub(crate) items: usize,
    /// How many of them did not have the kept tag already.
    pub(crate) added: usize,
}

/// The active tag record `id`: its row ID and header.
fn active_tag(tx: &Transaction<'_>, id: &str) -> Result<item::Header> {
    ItemId::try_from(id).map_err(Error::Invalid)?;
    item::read_header(tx, id)?
        .filter(|header| {
            header.value["meta"]["type"] == "tag" && header.value["meta"]["state"] == "active"
        })
        .ok_or_else(|| Error::Invalid("Merge only active tags.".to_owned()))
}

/// Merge tag `from` into `into` in one write: every item with `from` gets
/// `into` instead, without repeats, and `from` is archived. Items keep their
/// revisions, as edges are not part of them; their edge files are marked for
/// the next checkpoint.
pub(crate) fn merge(store: &Store, from: &str, into: &str) -> Result<MergedTags> {
    if from == into {
        return Err(Error::Invalid("Choose two different tags.".to_owned()));
    }
    let (from, into) = (from.to_owned(), into.to_owned());
    store.write(move |tx| {
        let source = active_tag(tx, &from)?;
        let target = active_tag(tx, &into)?;
        let mut items: Vec<(i64, String, Option<String>)> = Vec::new();
        {
            let mut statement = tx.prepare_cached(
                "SELECT r.source_id,e.uuid,i.type FROM relation r JOIN entity e ON e.id=r.source_id
                 LEFT JOIN item i ON i.id=r.source_id WHERE r.target_id=?1 AND r.kind='tag'",
            )?;
            let mut rows = statement.query([source.id])?;
            while let Some(row) = rows.next()? {
                items.push((row.get(0)?, row.get(1)?, row.get(2)?));
            }
        }
        let mut added = 0;
        {
            let mut insert = tx.prepare_cached(
                "INSERT INTO relation(source_id,kind,target_id) VALUES (?1,'tag',?2)
                 ON CONFLICT DO NOTHING",
            )?;
            for (item, ..) in &items {
                added += insert.execute(params![item, target.id])?;
            }
        }
        tx.prepare_cached("DELETE FROM relation WHERE target_id=?1 AND kind='tag'")?
            .execute([source.id])?;
        let mut published = Vec::new();
        let mut paths = BTreeSet::new();
        for (_, uuid, kind) in &items {
            let id = ItemId::try_from(uuid.as_str()).map_err(Error::corrupt)?;
            paths.insert(edge_files::path_for(edges::TAG, &id));
            if let Some(kind) = kind {
                let item_type: ItemType = serde_json::from_value(serde_json::json!(kind))?;
                published.push((uuid.as_str(), item_type));
            }
        }
        if !items.is_empty() {
            let pending: Vec<_> = published
                .iter()
                .map(|(id, item_type)| changes::Change {
                    id,
                    item_type: *item_type,
                    operation: ChangeOperation::Upsert,
                    revision: None,
                })
                .collect();
            let generation =
                changes::publish(tx, &BTreeSet::from([ChangeDomain::Items]), &pending)?;
            for path in &paths {
                git::mark_relation(tx, path, generation)?;
            }
        }
        let revision = source.value["revision"]
            .as_str()
            .ok_or_else(|| Error::corrupt("Tag has no revision."))?
            .to_owned();
        let patch = serde_json::Map::from_iter([("state".into(), serde_json::json!("archived"))]);
        let mut archived = source.value.clone();
        archived["meta"]["state"] = serde_json::json!("archived");
        mutations::check_removed_declaration(tx, &archived)?;
        mutations::metadata_from(tx, &from, &source, &revision, &patch)?;
        Ok(MergedTags {
            items: items.len(),
            added,
        })
    })
}

/// A tag suggested for a note, with how strongly the similar notes point at it.
#[derive(Debug, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
#[cfg_attr(test, derive(ts_rs::TS))]
pub(crate) struct SuggestedTag {
    pub(crate) id: String,
    pub(crate) name: String,
    /// How strongly the similar notes point at the tag, from 0 to 1.
    pub(crate) score: f64,
    /// How many of the similar notes have it.
    pub(crate) notes: usize,
}

/// Words too common in English to say what a note is about.
const STOPWORDS: &[&str] = &[
    "about", "after", "again", "also", "among", "and", "any", "are", "because", "been", "before",
    "being", "between", "both", "but", "can", "could", "did", "does", "down", "during", "each",
    "for", "from", "had", "has", "have", "her", "here", "hers", "him", "his", "how", "into", "its",
    "just", "more", "most", "not", "now", "off", "once", "one", "only", "other", "our", "out",
    "over", "own", "same", "she", "should", "some", "such", "than", "that", "the", "their", "them",
    "then", "there", "these", "they", "this", "those", "through", "too", "two", "under", "until",
    "very", "was", "were", "what", "when", "where", "which", "while", "who", "whom", "why", "will",
    "with", "would", "you", "your",
];
/// The note's words considered, by how often they occur in it.
const CANDIDATE_TERMS: usize = 64;
/// The most distinctive of those, by tf–idf, that find similar notes.
const QUERY_TERMS: usize = 12;
/// How many similar notes vote with their tags.
const SIMILAR_NOTES: usize = 30;

/// The note's most distinctive words as index tokens: frequent in the note
/// and rare in the full-text index, by tf–idf.
fn distinctive_terms(tx: &Transaction<'_>, text: &str) -> Result<Vec<String>> {
    let mut frequency: HashMap<String, usize> = HashMap::new();
    for token in normalize::tokens(text) {
        let text = token.text;
        if text.chars().count() >= 3
            && !text.chars().all(|character| character.is_ascii_digit())
            && !STOPWORDS.contains(&text.as_str())
        {
            *frequency.entry(text).or_default() += 1;
        }
    }
    let mut candidates: Vec<(String, usize)> = frequency.into_iter().collect();
    candidates.sort_by(|left, right| {
        right
            .1
            .cmp(&left.1)
            .then(right.0.len().cmp(&left.0.len()))
            .then(left.0.cmp(&right.0))
    });
    candidates.truncate(CANDIDATE_TERMS);
    let documents: i64 = tx.query_row(
        "SELECT count(*) FROM item INDEXED BY item_by_title WHERE type='page' AND state='active'",
        [],
        |row| row.get(0),
    )?;
    #[expect(clippy::cast_precision_loss, reason = "Counts far below 2^52.")]
    let documents = documents.max(1) as f64;
    let mut frequency_in_index =
        tx.prepare_cached("SELECT count(*) FROM item_fts WHERE item_fts MATCH ?1")?;
    let mut weighted = Vec::new();
    for (term, count) in candidates {
        let token = normalize::fts_token(&term);
        let found: i64 = frequency_in_index.query_row([&token], |row| row.get(0))?;
        #[expect(clippy::cast_precision_loss, reason = "Counts far below 2^52.")]
        let (found, count) = (found as f64, count as f64);
        // A word only this note has finds nothing; one in most notes says nothing.
        if found <= 1.0 || found >= documents {
            continue;
        }
        weighted.push((token, count.ln_1p() * (documents / found).ln()));
    }
    weighted.sort_by(|left, right| right.1.total_cmp(&left.1).then(left.0.cmp(&right.0)));
    weighted.truncate(QUERY_TERMS);
    Ok(weighted.into_iter().map(|(token, _)| token).collect())
}

/// The active notes, other than `own`, that best match any of `terms`, by
/// entity ID with their bm25 similarity (higher is closer).
fn similar_notes(tx: &Transaction<'_>, terms: &[String], own: i64) -> Result<Vec<(i64, f64)>> {
    let mut statement = tx.prepare_cached(
        "SELECT hit.item,min(hit.score) FROM (SELECT rowid/2 AS item,bm25(item_fts) AS score
           FROM item_fts WHERE item_fts MATCH ?1 ORDER BY rank LIMIT ?2) hit
         JOIN item i ON i.id=hit.item AND i.type='page' AND i.state='active'
         WHERE hit.item!=?3 GROUP BY hit.item ORDER BY min(hit.score) LIMIT ?4",
    )?;
    let mut rows = statement.query(params![
        terms.join(" OR "),
        i64::try_from(SIMILAR_NOTES * 4).unwrap_or(i64::MAX),
        own,
        i64::try_from(SIMILAR_NOTES).unwrap_or(i64::MAX)
    ])?;
    let mut similar = Vec::new();
    while let Some(row) = rows.next()? {
        // bm25 is lower for a better match.
        similar.push((row.get(0)?, -row.get::<_, f64>(1)?));
    }
    Ok(similar)
}

/// Up to `limit` existing active tags the note does not have: those on the
/// notes most similar to it, whose most distinctive words find them by bm25
/// and whose tags count by their similarity. A tag is never created.
pub(crate) fn suggest(tx: &Transaction<'_>, note: &str, limit: usize) -> Result<Vec<SuggestedTag>> {
    ItemId::try_from(note).map_err(Error::Invalid)?;
    let header = item::read_header(tx, note)?.ok_or(Error::NotFound)?;
    if header.value["meta"]["type"] != "page" {
        return Err(Error::Invalid("Only notes have suggested tags.".to_owned()));
    }
    let own: HashSet<String> = edges::tags_of(tx, note)?.into_iter().collect();
    let mut votes: HashMap<String, (String, f64, usize)> = HashMap::new();
    let similar = similar_votes(tx, note, &header, &own, &mut votes)?;
    #[expect(clippy::cast_precision_loss, reason = "At most thirty notes.")]
    let total = similar.max(1) as f64;
    let mut suggested: Vec<SuggestedTag> = votes
        .into_iter()
        .map(|(id, (name, weight, notes))| SuggestedTag {
            id,
            name,
            score: (weight / total).min(1.0),
            notes,
        })
        .collect();
    suggested.sort_by(|left, right| {
        right
            .score
            .total_cmp(&left.score)
            .then(right.notes.cmp(&left.notes))
            .then(left.name.cmp(&right.name))
    });
    suggested.truncate(limit);
    Ok(suggested)
}

/// Adds the tags of the notes most like `note` to `votes`, by their
/// similarity relative to the closest; returns how many notes voted.
fn similar_votes(
    tx: &Transaction<'_>,
    note: &str,
    header: &item::Header,
    own: &HashSet<String>,
    votes: &mut HashMap<String, (String, f64, usize)>,
) -> Result<usize> {
    let value = item::assemble(tx, header.value.clone(), header.id, true)?;
    let document = projections::document::project_item(&value, note).map_err(Error::Invalid)?;
    let terms = distinctive_terms(tx, &format!("{} {}", document.title, document.body))?;
    if terms.is_empty() {
        return Ok(0);
    }
    let similar = similar_notes(tx, &terms, header.id)?;
    let best = similar
        .iter()
        .map(|(_, score)| *score)
        .fold(0.0_f64, f64::max);
    if best <= 0.0 {
        return Ok(0);
    }
    let mut tags = tx.prepare_cached(
        "SELECT t.uuid,t.title FROM relation r JOIN item t ON t.id=r.target_id
         WHERE r.source_id=?1 AND r.kind='tag' AND t.type='tag' AND t.state='active'",
    )?;
    for (similar_note, score) in &similar {
        let weight = (score / best).max(0.0);
        let mut rows = tags.query([similar_note])?;
        while let Some(row) = rows.next()? {
            let id: String = row.get(0)?;
            if own.contains(&id) {
                continue;
            }
            let entry = votes
                .entry(id)
                .or_insert_with(|| (row.get(1).unwrap_or_default(), 0.0, 0));
            entry.1 += weight;
            entry.2 += 1;
        }
    }
    Ok(similar.len())
}

#[cfg(test)]
mod tests;
