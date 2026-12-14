// SPDX-License-Identifier: MPL-2.0
// Copyright (c) 2023–2026 BluInk

//! A note's connections, read in one snapshot from the page-link relations:
//! its neighbours either way, the links among them and the notes they link
//! to that it does not. `domain::project::connections` ranks the suggestions.
use crate::domain::project::connections::{
    self, ConnectedNote, LINKED_FROM_LIMIT, NoteConnections, SUGGESTION_CANDIDATES,
    SUGGESTION_LIMIT, SuggestedNote,
};
use crate::domain::project::identity::ItemId;
use crate::store::{Error, Result};
use rusqlite::{OptionalExtension, Transaction, params};
use std::collections::{BTreeMap, HashMap};

/// An active note's identity, title and summary, from its local ID.
const NOTE_COLUMNS: &str = "n.id, n.uuid, n.title,
    CASE WHEN json_type(n.header_json, '$.meta.summary') = 'text'
         THEN json_extract(n.header_json, '$.meta.summary') END";
const ACTIVE_NOTE: &str = "n.type = 'page' AND n.state = 'active'";

struct Note {
    id: String,
    title: String,
    summary: Option<String>,
}

fn note_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<(i64, Note)> {
    Ok((
        row.get(0)?,
        Note {
            id: row.get(1)?,
            title: row.get(2)?,
            summary: row
                .get::<_, Option<String>>(3)?
                .filter(|summary| !summary.trim().is_empty()),
        },
    ))
}

pub(crate) fn read(tx: &Transaction<'_>, note: &str) -> Result<NoteConnections> {
    ItemId::try_from(note).map_err(Error::Invalid)?;
    let focus: i64 = tx
        .query_row(
            "SELECT id FROM item WHERE uuid = ?1 AND type = 'page'",
            [note],
            |row| row.get(0),
        )
        .optional()?
        .ok_or(Error::NotFound)?;

    // Its neighbours by local ID: what it links to, then what links to it.
    let mut neighbours: BTreeMap<i64, (Note, bool, bool)> = BTreeMap::new();
    let mut out = tx.prepare_cached(&format!(
        "SELECT {NOTE_COLUMNS} FROM relation r JOIN item n ON n.id = r.target_id
         WHERE r.source_id = ?1 AND r.kind = 'reference' AND {ACTIVE_NOTE} AND n.id <> ?1"
    ))?;
    for row in out.query_map([focus], note_row)? {
        let (local, found) = row?;
        neighbours.insert(local, (found, true, false));
    }
    let linked_from = count_linked_from(tx, focus)?;
    let mut back = tx.prepare_cached(&format!(
        "SELECT {NOTE_COLUMNS} FROM relation r JOIN item n ON n.id = r.source_id
         WHERE r.target_id = ?1 AND r.kind = 'reference' AND {ACTIVE_NOTE} AND n.id <> ?1
         ORDER BY n.modified_ms DESC, n.uuid LIMIT ?2"
    ))?;
    #[expect(clippy::cast_possible_wrap, reason = "The limit is a small constant.")]
    for row in back.query_map(params![focus, LINKED_FROM_LIMIT as i64], note_row)? {
        let (local, found) = row?;
        neighbours
            .entry(local)
            .and_modify(|entry| entry.2 = true)
            .or_insert((found, false, true));
    }

    // Every neighbour's own links: among the neighbours they are the map's
    // links; elsewhere, each one is a vote for that note.
    let mut ordered: Vec<(i64, &(Note, bool, bool))> = neighbours
        .iter()
        .map(|(local, entry)| (*local, entry))
        .collect();
    ordered.sort_by(|left, right| {
        left.1
            .0
            .title
            .cmp(&right.1.0.title)
            .then(left.0.cmp(&right.0))
    });
    let index: HashMap<i64, usize> = ordered
        .iter()
        .enumerate()
        .map(|(position, (local, _))| (*local, position))
        .collect();
    let mut targets = tx.prepare_cached(
        "SELECT r.target_id FROM relation r JOIN item n ON n.id = r.target_id
         WHERE r.source_id = ?1 AND r.kind = 'reference' AND n.type = 'page' AND n.state = 'active'",
    )?;
    let mut links = Vec::new();
    let mut votes: HashMap<i64, usize> = HashMap::new();
    for (position, (local, _)) in ordered.iter().enumerate() {
        for target in targets.query_map([local], |row| row.get::<_, i64>(0))? {
            let target = target?;
            if target == *local || target == focus {
                continue;
            }
            match index.get(&target) {
                Some(&other) => links.push([position, other]),
                None => *votes.entry(target).or_default() += 1,
            }
        }
    }

    Ok(NoteConnections {
        notes: ordered
            .into_iter()
            .map(|(_, (found, links_to, links_here))| ConnectedNote {
                id: found.id.clone(),
                title: found.title.clone(),
                summary: found.summary.clone(),
                links_to: *links_to,
                links_here: *links_here,
            })
            .collect(),
        linked_from,
        links,
        suggestions: suggestions(tx, votes)?,
    })
}

/// The notes most of the neighbours' votes went to, named and ranked.
fn suggestions(tx: &Transaction<'_>, votes: HashMap<i64, usize>) -> Result<Vec<SuggestedNote>> {
    let mut candidates: Vec<(i64, usize)> = votes
        .into_iter()
        .filter(|(_, count)| *count >= connections::SUGGESTION_MIN_NEIGHBOURS)
        .collect();
    candidates.sort_by(|left, right| right.1.cmp(&left.1).then(left.0.cmp(&right.0)));
    candidates.truncate(SUGGESTION_CANDIDATES);
    let mut named = tx.prepare_cached(&format!(
        "SELECT {NOTE_COLUMNS} FROM item n WHERE n.id = ?1"
    ))?;
    let mut suggested = Vec::with_capacity(candidates.len());
    for (local, count) in candidates {
        let (_, found) = named.query_row([local], note_row)?;
        suggested.push(SuggestedNote {
            id: found.id,
            title: found.title,
            summary: found.summary,
            neighbours: count,
            linked_from: count_linked_from(tx, local)?,
        });
    }
    Ok(connections::rank_suggestions(suggested, SUGGESTION_LIMIT))
}

/// How many other active notes link to the note.
fn count_linked_from(tx: &Transaction<'_>, note: i64) -> Result<usize> {
    let count: i64 = tx
        .prepare_cached(
            "SELECT count(*) FROM relation r JOIN item n ON n.id = r.source_id
         WHERE r.target_id = ?1 AND r.kind = 'reference' AND n.type = 'page' AND n.state = 'active'
           AND n.id <> ?1",
        )?
        .query_row([note], |row| row.get(0))?;
    Ok(usize::try_from(count).unwrap_or_default())
}

#[cfg(test)]
mod tests;
