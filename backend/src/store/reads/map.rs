// SPDX-License-Identifier: MPL-2.0
// Copyright (c) 2023–2026 BluInk

//! The facts a map is made from, read in one snapshot: the notes in scope,
//! the facet values each holds and the page links between them.
//! `domain::project::map` groups and ranks.
use crate::domain::project::map::{
    self, FacetValue, MapEdges, MapFacts, MapGroupBy, MapGroupKind, MapMode, MapResult, NoteFact,
};
use crate::domain::project::query::QueryDocument;
use crate::domain::project::types::MetadataFieldValueType as Type;
use crate::store::{Result, fields, folders, query};
use rusqlite::{Transaction, params_from_iter, types::Value};
use std::collections::{BTreeSet, HashMap, HashSet};

pub(crate) struct MapRead<'a> {
    /// The notes mapped: the folder's notes query, with the view's and the
    /// location's conditions. Only active pages are ever mapped.
    pub(crate) scope: &'a QueryDocument,
    /// The search, which dims the notes it does not hold.
    pub(crate) search: Option<&'a QueryDocument>,
    pub(crate) group_by: &'a MapGroupBy,
    pub(crate) edges: MapEdges,
    pub(crate) mode: MapMode,
    pub(crate) limit: usize,
    pub(crate) timezone: jiff::tz::TimeZone,
}

pub(crate) fn read(tx: &Transaction<'_>, request: &MapRead<'_>) -> Result<MapResult> {
    let scope = QueryDocument::active_pages()
        .compose(request.scope)
        .map_err(crate::store::Error::InvalidQuery)?;
    let (selection, parameters) =
        query::compile_filter(tx, &scope, request.timezone.clone(), 0)?.selection();
    let selected = Selected {
        sql: &selection,
        parameters: &parameters,
    };
    let mut facts = MapFacts::default();
    let mut index: HashMap<i64, u32> = HashMap::new();
    let mut stamps: Vec<(i64, i64)> = Vec::new();
    {
        let mut statement = tx.prepare(&format!(
            "SELECT i.id,i.uuid,i.title,i.created_ms,i.modified_ms FROM item i
             WHERE i.id IN ({selection}) AND i.type='page' AND i.state='active'
             ORDER BY i.title_sort,i.uuid"
        ))?;
        let mut rows = statement.query(params_from_iter(parameters.iter()))?;
        while let Some(row) = rows.next()? {
            index.insert(row.get(0)?, position(facts.notes.len()));
            facts.notes.push(NoteFact {
                id: row.get(1)?,
                title: row.get(2)?,
                values: Vec::new(),
                matches: true,
            });
            stamps.push((row.get(3)?, row.get(4)?));
        }
    }
    let mut values = Values::default();
    match request.group_by.kind {
        MapGroupKind::Tag => tags(tx, &selected, &index, &mut facts, &mut values)?,
        MapGroupKind::Property => {
            let key = request.group_by.key.as_deref().unwrap_or_default();
            property(
                tx,
                &selected,
                key,
                &stamps,
                request,
                &index,
                &mut facts,
                &mut values,
            )?;
        }
        MapGroupKind::Folder => {
            smart_folders(tx, &selected, request, &index, &mut facts, &mut values)?;
        }
    }
    facts.values = values.list;
    map::dedup_values(&mut facts);
    if request.mode == MapMode::Facets {
        return Ok(map::facets_map(&facts));
    }
    if let Some(search) = request.search.filter(|search| !search.is_empty()) {
        let searched = scope
            .compose(search)
            .map_err(crate::store::Error::InvalidQuery)?;
        let found = ids(tx, &searched, request.timezone.clone(), &index)?;
        for (at, note) in facts.notes.iter_mut().enumerate() {
            note.matches = found.contains(&position(at));
        }
    }
    facts.links = links(tx, &selected, &index)?;
    Ok(map::notes_map(&facts, request.edges, request.limit))
}

/// The scope's selection and its bindings, reused by every read below.
struct Selected<'a> {
    sql: &'a str,
    parameters: &'a [Value],
}

/// Facet values by key as they are first found, each with its name.
#[derive(Default)]
struct Values {
    list: Vec<FacetValue>,
    by_key: HashMap<String, u32>,
}

impl Values {
    fn of(&mut self, key: &str, name: impl FnOnce() -> String) -> u32 {
        if let Some(found) = self.by_key.get(key) {
            return *found;
        }
        let at = position(self.list.len());
        self.list.push(FacetValue {
            key: key.to_owned(),
            name: name(),
        });
        self.by_key.insert(key.to_owned(), at);
        at
    }
}

fn position(value: usize) -> u32 {
    u32::try_from(value).unwrap_or(u32::MAX)
}

fn hold(facts: &mut MapFacts, index: &HashMap<i64, u32>, note: i64, value: u32) {
    if let Some(at) = index.get(&note) {
        facts.notes[*at as usize].values.push(value);
    }
}

fn tags(
    tx: &Transaction<'_>,
    selected: &Selected<'_>,
    index: &HashMap<i64, u32>,
    facts: &mut MapFacts,
    values: &mut Values,
) -> Result<()> {
    let names: HashMap<String, String> = tx
        .prepare_cached("SELECT uuid,title FROM item WHERE type='tag' AND state='active'")?
        .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?
        .collect::<rusqlite::Result<_>>()?;
    let mut statement = tx.prepare(&format!(
        "SELECT r.source_id,e.uuid FROM relation r JOIN entity e ON e.id=r.target_id
         WHERE r.kind='tag' AND r.source_id IN ({})",
        selected.sql
    ))?;
    let mut rows = statement.query(params_from_iter(selected.parameters.iter()))?;
    while let Some(row) = rows.next()? {
        let id: String = row.get(1)?;
        let value = values.of(&id, || {
            names.get(&id).cloned().unwrap_or_else(|| id.clone())
        });
        hold(facts, index, row.get(0)?, value);
    }
    Ok(())
}

/// A date's year, or its month when every dated note is in one year.
fn date_values(dated: &[(u32, String)], facts: &mut MapFacts, values: &mut Values) {
    let years: BTreeSet<&str> = dated.iter().filter_map(|(_, date)| date.get(..4)).collect();
    let width = if years.len() == 1 { 7 } else { 4 };
    for (note, date) in dated {
        if let Some(period) = date.get(..width) {
            let value = values.of(period, || period.to_owned());
            facts.notes[*note as usize].values.push(value);
        }
    }
}

#[expect(
    clippy::too_many_arguments,
    reason = "One read's scope, request and accumulators, kept apart for clarity."
)]
fn property(
    tx: &Transaction<'_>,
    selected: &Selected<'_>,
    key: &str,
    stamps: &[(i64, i64)],
    request: &MapRead<'_>,
    index: &HashMap<i64, u32>,
    facts: &mut MapFacts,
    values: &mut Values,
) -> Result<()> {
    if matches!(key, "created" | "modified") {
        let dated: Vec<(u32, String)> = stamps
            .iter()
            .enumerate()
            .filter_map(|(at, (created, modified))| {
                let ms = if key == "created" {
                    *created
                } else {
                    *modified
                };
                let day = jiff::Timestamp::from_millisecond(ms)
                    .ok()?
                    .to_zoned_datetime(request.timezone.clone())
                    .date();
                Some((position(at), day.to_string()))
            })
            .collect();
        date_values(&dated, facts, values);
        return Ok(());
    }
    let definitions = fields::definitions(tx)?;
    let Some(field) = definitions.get(key) else {
        return Ok(());
    };
    let mut parameters = selected.parameters.to_vec();
    parameters.push(Value::Integer(field.id));
    let mut statement = tx.prepare(&format!(
        "SELECT v.item_id,v.text_value,v.number_value FROM field_value v
         WHERE v.field_id=?{} AND v.item_id IN ({}) ORDER BY v.item_id,v.id",
        parameters.len(),
        selected.sql
    ))?;
    let mut rows = statement.query(params_from_iter(parameters.iter()))?;
    let is_date = matches!(field.kind, Type::Date | Type::DateTime | Type::Timestamp);
    let mut dated = Vec::new();
    while let Some(row) = rows.next()? {
        let note: i64 = row.get(0)?;
        let text: Option<String> = row.get(1)?;
        let number: Option<f64> = row.get(2)?;
        let Some(value) = text.or_else(|| number.map(number_text)) else {
            continue;
        };
        if is_date {
            if let Some(at) = index.get(&note) {
                dated.push((*at, value));
            }
        } else if !value.is_empty() {
            let at = values.of(&value, || value.clone());
            hold(facts, index, note, at);
        }
    }
    if is_date {
        date_values(&dated, facts, values);
    }
    Ok(())
}

fn number_text(number: f64) -> String {
    if number.fract() == 0.0 && number.abs() < 1e15 {
        format!("{number:.0}")
    } else {
        number.to_string()
    }
}

/// The smart folders each note is in; All notes holds every note, so it splits nothing.
fn smart_folders(
    tx: &Transaction<'_>,
    selected: &Selected<'_>,
    request: &MapRead<'_>,
    index: &HashMap<i64, u32>,
    facts: &mut MapFacts,
    values: &mut Values,
) -> Result<()> {
    for folder in folders::active(tx, "smart_folder")? {
        let Ok(content) = crate::domain::project::folders::read_folder(&folder["content"]) else {
            continue;
        };
        if content.builtin.is_some() {
            continue;
        }
        let Ok(rules) = crate::domain::project::folders::notes_query(&content.query) else {
            continue;
        };
        let id = folder["id"].as_str().unwrap_or_default().to_owned();
        let title = folder["meta"]["title"]
            .as_str()
            .unwrap_or_default()
            .to_owned();
        let (folder_selection, folder_parameters) = query::compile_filter(
            tx,
            &rules,
            request.timezone.clone(),
            selected.parameters.len(),
        )?
        .selection();
        let mut parameters = selected.parameters.to_vec();
        parameters.extend(folder_parameters);
        let members: Vec<i64> = tx
            .prepare(&format!(
                "SELECT id FROM item WHERE id IN ({}) AND id IN ({folder_selection})",
                selected.sql
            ))?
            .query_map(params_from_iter(parameters.iter()), |row| row.get(0))?
            .collect::<rusqlite::Result<_>>()?;
        if members.is_empty() {
            continue;
        }
        let value = values.of(&id, || title);
        for note in members {
            hold(facts, index, note, value);
        }
    }
    Ok(())
}

/// The notes in scope a query holds, as note indexes.
fn ids(
    tx: &Transaction<'_>,
    document: &QueryDocument,
    timezone: jiff::tz::TimeZone,
    index: &HashMap<i64, u32>,
) -> Result<HashSet<u32>> {
    let (selection, parameters) = query::compile_filter(tx, document, timezone, 0)?.selection();
    let mut statement = tx.prepare(&format!("SELECT id FROM ({selection})"))?;
    let mut rows = statement.query(params_from_iter(parameters.iter()))?;
    let mut found = HashSet::new();
    while let Some(row) = rows.next()? {
        if let Some(at) = index.get(&row.get::<_, i64>(0)?) {
            found.insert(*at);
        }
    }
    Ok(found)
}

/// Page links from notes in scope to notes in scope.
fn links(
    tx: &Transaction<'_>,
    selected: &Selected<'_>,
    index: &HashMap<i64, u32>,
) -> Result<Vec<(u32, u32)>> {
    let mut statement = tx.prepare(&format!(
        "SELECT r.source_id,r.target_id FROM relation r
         WHERE r.kind='reference' AND r.source_id IN ({})",
        selected.sql
    ))?;
    let mut rows = statement.query(params_from_iter(selected.parameters.iter()))?;
    let mut links = Vec::new();
    while let Some(row) = rows.next()? {
        if let (Some(source), Some(target)) = (
            index.get(&row.get::<_, i64>(0)?),
            index.get(&row.get::<_, i64>(1)?),
        ) {
            links.push((*source, *target));
        }
    }
    Ok(links)
}

#[cfg(test)]
mod tests;
