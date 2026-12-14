// SPDX-License-Identifier: MPL-2.0
// Copyright (c) 2023–2026 BluInk

use super::{compile, compile_filter};
use crate::domain::project::query::QueryDocument;
use crate::records::items::{PublicItem, QueryItemsResult, TaskCounts};
use crate::store::Result;
use rusqlite::{Transaction, params_from_iter, types::Value};
#[cfg(test)]
use std::fmt::Write as _;

pub(crate) struct SearchOptions {
    pub(crate) content: bool,
    pub(crate) limit: u32,
    pub(crate) offset: u32,
    pub(crate) timezone: jiff::tz::TimeZone,
}

pub(crate) fn search(
    tx: &Transaction<'_>,
    document: &QueryDocument,
    options: &SearchOptions,
) -> Result<QueryItemsResult> {
    let query = compile(tx, document, options.timezone.clone())?;
    let parameters = &query.parameters[..query.filter_parameters];
    let count_sql = format!(
        "{}SELECT count(*) FROM item i INDEXED BY {} WHERE {}",
        query.with(),
        query.index,
        query.filter
    );
    let count = tx
        .prepare_cached(&count_sql)?
        .query_row(params_from_iter(parameters.iter()), |row| {
            super::read_count(row, 0)
        })?;
    let mut parameters = query.parameters.clone();
    parameters.push(Value::Integer(i64::from(options.limit)));
    let limit = parameters.len();
    parameters.push(Value::Integer(i64::from(options.offset)));
    let offset = parameters.len();
    let sql = format!(
        "{}SELECT i.uuid FROM {} WHERE {} ORDER BY {} LIMIT ?{limit} OFFSET ?{offset}",
        query.with(),
        query.from,
        query.filter,
        query.ordering.join(",")
    );
    let mut statement = tx.prepare_cached(&sql)?;
    let ids = statement
        .query_map(params_from_iter(parameters.iter()), |row| {
            row.get::<_, String>(0)
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    let items = if options.content {
        ids.iter()
            .map(|id| crate::store::reads::items::read_item(tx, id, true))
            .collect::<Result<_>>()?
    } else {
        cards(tx, &ids)?
    };
    Ok(QueryItemsResult { items, count })
}

/// Hydrate the selected page in one statement, preserving its original order.
/// Tags are their item IDs, sorted. A page with tasks also carries how many it has and how many are open.
fn cards(tx: &Transaction<'_>, ids: &[String]) -> Result<Vec<PublicItem>> {
    let mut stmt = tx.prepare_cached(
        "SELECT i.uuid,i.revision,i.header_json->>'$.createdAt',i.header_json->>'$.modifiedAt',
            i.header_json->'$.meta',p.preview,p.preview_image,
            (SELECT json_group_array(e.uuid ORDER BY e.uuid) FROM relation r
             JOIN entity e ON e.id=r.target_id WHERE r.source_id=i.id AND r.kind='tag'),
            (SELECT count(*) FROM task_projection t JOIN item ti ON ti.id=t.item_id
             WHERE t.note_id=i.id AND ti.state='active'),
            (SELECT count(*) FROM task_projection t JOIN item ti ON ti.id=t.item_id
             WHERE t.note_id=i.id AND ti.state='active' AND t.completed_ms IS NULL)
         FROM json_each(?1) selected JOIN item i ON i.uuid=selected.value
         LEFT JOIN item_projection p ON p.item_id=i.id ORDER BY selected.key",
    )?;
    let mut rows = stmt.query([serde_json::to_string(ids)?])?;
    let mut items = Vec::with_capacity(ids.len());
    while let Some(row) = rows.next()? {
        let tags: Vec<String> = serde_json::from_str(&row.get::<_, String>(7)?)?;
        let preview: Option<String> = row.get(5)?;
        items.push(PublicItem {
            id: row.get(0)?,
            version: row.get(1)?,
            created_at: row.get(2)?,
            modified_at: row.get(3)?,
            meta: serde_json::from_str(&row.get::<_, String>(4)?)?,
            content: serde_json::Map::new(),
            tags: (!tags.is_empty()).then_some(tags),
            preview: preview.filter(|s| !s.is_empty()),
            preview_image: row.get(6)?,
            tasks: match row.get::<_, u32>(8)? {
                0 => None,
                total => Some(TaskCounts {
                    open: row.get(9)?,
                    total,
                }),
            },
        });
    }
    Ok(items)
}

/// Every match in UUID order, for membership assertions.
#[cfg(test)]
pub(crate) fn matching_ids(
    tx: &Transaction<'_>,
    document: &QueryDocument,
    candidates: Option<&[String]>,
    timezone: jiff::tz::TimeZone,
) -> Result<Vec<String>> {
    let mut query = compile_filter(tx, document, timezone, 0)?;
    if let Some(candidates) = candidates {
        if candidates.is_empty() {
            return Ok(Vec::new());
        }
        // A single table-valued parameter also handles a whole folder without
        // crossing SQLite's host-parameter limit or interpolating identifiers.
        query
            .parameters
            .push(Value::Text(serde_json::to_string(candidates)?));
        // Resolve UUIDs to local IDs so the ID-first header index can seek.
        let _ = write!(
            query.filter,
            " AND i.id IN (SELECT id FROM item WHERE uuid IN (SELECT value FROM json_each(?{})))",
            query.parameters.len()
        );
    }
    let sql = format!(
        "{}SELECT i.uuid FROM item i INDEXED BY item_query_header WHERE {} ORDER BY i.uuid",
        query.with(),
        query.filter
    );
    Ok(tx
        .prepare(&sql)?
        .query_map(params_from_iter(query.parameters.iter()), |row| row.get(0))?
        .collect::<rusqlite::Result<_>>()?)
}

/// Cards for the active pages among a short candidate list that match the
/// document, in first-candidate order without duplicates. Candidates drive the
/// join, so the cost follows the list rather than the project.
pub(crate) fn candidate_page_cards(
    tx: &Transaction<'_>,
    document: &QueryDocument,
    candidates: &[String],
    limit: u8,
    timezone: jiff::tz::TimeZone,
) -> Result<Vec<PublicItem>> {
    if candidates.is_empty() {
        return Ok(Vec::new());
    }
    let mut query = compile_filter(tx, document, timezone, 0)?;
    query
        .parameters
        .push(Value::Text(serde_json::to_string(candidates)?));
    let selected = query.parameters.len();
    query.parameters.push(Value::Integer(i64::from(limit)));
    let limit = query.parameters.len();
    let sql = format!(
        "{}SELECT i.uuid FROM json_each(?{selected}) selected CROSS JOIN item i ON i.uuid=selected.value
         WHERE {} AND i.type='page' AND i.state='active'
         GROUP BY i.id ORDER BY min(selected.key) LIMIT ?{limit}",
        query.with(),
        query.filter
    );
    let ids = tx
        .prepare(&sql)?
        .query_map(params_from_iter(query.parameters.iter()), |row| row.get(0))?
        .collect::<rusqlite::Result<Vec<String>>>()?;
    cards(tx, &ids)
}

/// Export discovery keeps explicit/relevance order without loading result cards.
pub(crate) fn ordered_ids(
    tx: &Transaction<'_>,
    document: &QueryDocument,
    timezone: jiff::tz::TimeZone,
) -> Result<Vec<String>> {
    let query = compile(tx, document, timezone)?;
    let sql = format!(
        "{}SELECT i.uuid FROM {} WHERE {} ORDER BY {}",
        query.with(),
        query.from,
        query.filter,
        query.ordering.join(",")
    );
    Ok(tx
        .prepare(&sql)?
        .query_map(params_from_iter(query.parameters.iter()), |row| row.get(0))?
        .collect::<rusqlite::Result<_>>()?)
}
