// SPDX-License-Identifier: MPL-2.0
// Copyright (c) 2023–2026 BluInk

use crate::catalogue::{FacetEntry, TagEntry};
use crate::domain::project::{query::QueryDocument, types::FacetKind};
use crate::records::TargetCount;
use crate::store::{Error, Result};
use rusqlite::{Transaction, params_from_iter, types::Value};

/// Counts the facets on the owners that carry every selected one and, given
/// `scope`, are active pages matching it, such as a folder's notes. Labels
/// are chosen and counted by key, tags by item ID; both match exactly.
/// Fields are counted by key, as the owners with a value in each, such as
/// the choice a new board of a folder's notes should group by; none is
/// chosen.
pub(crate) fn facet_counts(
    tx: &Transaction<'_>,
    kind: FacetKind,
    selected: &[String],
    source_type: Option<&str>,
    scope: Option<&QueryDocument>,
) -> Result<Vec<TargetCount>> {
    if kind == FacetKind::Field {
        if !selected.is_empty() {
            return Err(Error::Invalid("Fields are counted, never chosen.".into()));
        }
        return field_counts(tx, source_type, scope);
    }
    if selected.is_empty() && source_type == Some("page") && scope.is_none() {
        let rows = match kind {
            FacetKind::Label => label_catalogue(tx)?
                .into_iter()
                .map(|row| (row.key, row.usage_count))
                .collect::<Vec<_>>(),
            FacetKind::Tag => tag_catalogue(tx)?
                .into_iter()
                .map(|row| (row.id, row.usage_count))
                .collect(),
            FacetKind::Field => unreachable!("fields are counted above"),
        };
        return Ok(rows
            .into_iter()
            .filter(|(_, count)| *count > 0)
            .map(|(tid, count)| TargetCount { tid, count })
            .collect());
    }
    // A tag's row has no key: its item ID is its identity.
    let (column, namespace) = match kind {
        FacetKind::Label => ("named_key", " AND target.named_kind=?1"),
        FacetKind::Tag => ("uuid", ""),
        FacetKind::Field => unreachable!("fields are counted above"),
    };
    let mut parameters = vec![Value::Text(kind.as_str().into())];
    let mut conditions = vec!["i.state='active'".to_owned()];
    let mut excluded = Vec::new();
    if let Some(source_type) = source_type {
        parameters.push(Value::Text(source_type.into()));
        conditions.push(format!("i.type=?{}", parameters.len()));
    }
    for key in selected {
        parameters.push(Value::Text(key.clone()));
        let key_parameter = parameters.len();
        let target = format!("target.{column}=?{key_parameter}");
        conditions.push(format!("i.id IN (SELECT chosen.source_id FROM relation chosen WHERE chosen.kind=?1 AND chosen.target_id IN (SELECT target.id FROM entity target WHERE {target}{namespace}))"));
        excluded.push(format!("e.{column}<>?{key_parameter}"));
    }
    if let Some(scope) = scope {
        let document = QueryDocument::active_pages()
            .compose(scope)
            .map_err(Error::InvalidQuery)?;
        let (selection, values) = super::compile_filter(
            tx,
            &document,
            crate::store::reads::timezone(tx)?,
            parameters.len(),
        )?
        .selection();
        parameters.extend(values);
        conditions.push(format!("i.id IN ({selection})"));
    }
    // A selected facet or a scope already provides owner IDs. Seek those
    // headers, then count only the matching owners' outgoing edges through
    // the source PK.
    let (candidate_index, related) = if selected.is_empty() && scope.is_none() {
        (
            "item_by_modified",
            "FROM relation other INDEXED BY relation_reverse WHERE other.kind=?1 AND other.source_id IN (SELECT id FROM candidates)",
        )
    } else {
        (
            "item_query_header",
            "FROM candidates c CROSS JOIN relation other WHERE other.source_id=c.id AND other.kind=?1",
        )
    };
    let sql = format!(
        "WITH candidates AS MATERIALIZED (SELECT i.id FROM item i INDEXED BY {candidate_index} WHERE {}),
         counts AS (SELECT other.target_id,count(*) AS total {related} GROUP BY other.target_id)
         SELECT e.{column},counts.total FROM counts JOIN entity e ON e.id=counts.target_id {} ORDER BY e.{column}",
        conditions.join(" AND "),
        if excluded.is_empty() {
            String::new()
        } else {
            format!("WHERE {}", excluded.join(" AND "))
        }
    );
    read_counts(tx, &sql, params_from_iter(parameters.iter()))
}

/// The active owners of `source_type` matching `scope` with a value in each
/// field, by field key, through the field presence index.
fn field_counts(
    tx: &Transaction<'_>,
    source_type: Option<&str>,
    scope: Option<&QueryDocument>,
) -> Result<Vec<TargetCount>> {
    let mut parameters = Vec::new();
    let mut conditions = vec!["i.state='active'".to_owned()];
    if let Some(source_type) = source_type {
        parameters.push(Value::Text(source_type.into()));
        conditions.push(format!("i.type=?{}", parameters.len()));
    }
    if let Some(scope) = scope {
        let document = QueryDocument::active_pages()
            .compose(scope)
            .map_err(Error::InvalidQuery)?;
        let (selection, values) = super::compile_filter(
            tx,
            &document,
            crate::store::reads::timezone(tx)?,
            parameters.len(),
        )?
        .selection();
        parameters.extend(values);
        conditions.push(format!("i.id IN ({selection})"));
    }
    let sql = format!(
        "WITH candidates AS MATERIALIZED (SELECT i.id FROM item i WHERE {})
         SELECT d.key,count(*) FROM candidates c
         JOIN field_presence p ON p.item_id=c.id AND p.value_state='value'
         JOIN field_definition d ON d.id=p.field_id
         GROUP BY d.key ORDER BY d.key",
        conditions.join(" AND ")
    );
    read_counts(tx, &sql, params_from_iter(parameters.iter()))
}

pub(in crate::store) fn rebuild_page_counts(tx: &Transaction<'_>) -> Result<()> {
    tx.execute_batch(
        "DELETE FROM page_facet_count;
         INSERT INTO page_facet_count
         SELECT r.kind,r.target_id,count(*)
         FROM item i INDEXED BY item_by_modified
         CROSS JOIN relation r ON r.source_id=i.id AND r.kind IN ('tag','label')
         WHERE i.type='page' AND i.state='active'
         GROUP BY r.kind,r.target_id;",
    )?;
    Ok(())
}

/// Labels used by active pages or declared, by key.
pub(crate) fn label_catalogue(tx: &Transaction<'_>) -> Result<Vec<FacetEntry>> {
    let sql = "
        SELECT e.named_key,coalesce(c.usage_count,0),decl.id IS NULL
        FROM entity e
        LEFT JOIN page_facet_count c ON c.kind='label' AND c.target_id=e.id
        LEFT JOIN item decl INDEXED BY item_query_header ON decl.id=e.id AND decl.state='active'
        WHERE e.named_kind='label' AND (c.usage_count>0 OR decl.id IS NOT NULL)
        ORDER BY e.named_key";
    Ok(tx
        .prepare_cached(sql)?
        .query_map([], |row| {
            Ok(FacetEntry {
                key: row.get(0)?,
                usage_count: super::read_count(row, 1)?,
                inferred: row.get(2)?,
            })
        })?
        .collect::<rusqlite::Result<_>>()?)
}

/// Active tag records and the tags active pages use without one, by name and
/// then ID; a tag with no active record is inferred and has no name.
pub(crate) fn tag_catalogue(tx: &Transaction<'_>) -> Result<Vec<TagEntry>> {
    // Declared tags come whole from their name index; only a tag pages use
    // without a record reads the entity table, for its ID.
    let sql = "
        WITH declared AS (
            SELECT id,uuid,title,title_sort FROM item INDEXED BY item_tag_names
            WHERE type='tag' AND state='active'
        )
        SELECT uuid,name,usage_count,inferred FROM (
            SELECT d.uuid AS uuid,d.title AS name,coalesce(c.usage_count,0) AS usage_count,
                0 AS inferred,d.title_sort AS sort
            FROM declared d
            LEFT JOIN page_facet_count c ON c.kind='tag' AND c.target_id=d.id
            UNION ALL
            SELECT e.uuid,NULL,c.usage_count,1,NULL
            FROM page_facet_count c JOIN entity e ON e.id=c.target_id
            WHERE c.kind='tag' AND c.usage_count>0 AND c.target_id NOT IN (SELECT id FROM declared)
        )
        ORDER BY inferred,sort,uuid";
    Ok(tx
        .prepare_cached(sql)?
        .query_map([], |row| {
            Ok(TagEntry {
                id: row.get(0)?,
                name: row.get(1)?,
                usage_count: super::read_count(row, 2)?,
                inferred: row.get(3)?,
            })
        })?
        .collect::<rusqlite::Result<_>>()?)
}

fn read_counts(
    tx: &Transaction<'_>,
    sql: &str,
    parameters: impl rusqlite::Params,
) -> Result<Vec<TargetCount>> {
    Ok(tx
        .prepare_cached(sql)?
        .query_map(parameters, |row| {
            Ok(TargetCount {
                tid: row.get(0)?,
                count: super::read_count(row, 1)?,
            })
        })?
        .collect::<rusqlite::Result<_>>()?)
}
