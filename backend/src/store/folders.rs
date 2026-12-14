// SPDX-License-Identifier: MPL-2.0
// Copyright (c) 2023–2026 BluInk

//! Smart folders. Writes go through the ordinary canonical writer, which
//! keeps the rules between folders and the dashboards inside them: a
//! folder's default, when written, is an active dashboard inside it.
use rusqlite::Transaction;
use serde_json::{Map, Value, json};

use super::{Error, Result, Store, commands, item, mutations, project};
use crate::domain::project::folders::{self, FieldChange, Placement};

/// The one active All notes folder's ID; a project without exactly one is
/// not valid.
pub(crate) fn require_all_notes(tx: &Transaction<'_>) -> Result<String> {
    let ids: Vec<String> = tx
        .prepare_cached(
            "SELECT i.uuid FROM item i JOIN item_body b ON b.item_id=i.id
             WHERE i.type='smart_folder' AND i.state='active'
             AND json_extract(b.content_json,'$.builtin')='all_notes'",
        )?
        .query_map([], |row| row.get(0))?
        .collect::<rusqlite::Result<_>>()?;
    match <[String; 1]>::try_from(ids) {
        Ok([id]) => Ok(id),
        Err(_) => Err(Error::Invalid(
            "A project needs exactly one active All notes folder.".to_owned(),
        )),
    }
}

/// Every active item of `kind`, with content, by place and then ID.
pub(crate) fn active(tx: &Transaction<'_>, kind: &str) -> Result<Vec<Value>> {
    let ids: Vec<String> = tx
        .prepare_cached(
            "SELECT i.uuid FROM item i JOIN item_body b ON b.item_id=i.id
             WHERE i.type=?1 AND i.state='active'
             ORDER BY json_extract(b.content_json,'$.position'), i.uuid",
        )?
        .query_map([kind], |row| row.get(0))?
        .collect::<rusqlite::Result<_>>()?;
    ids.iter()
        .filter_map(|id| item::read(tx, id, true).transpose())
        .collect()
}

/// (ID, place) of the active siblings a record is placed among, leaving `except` out.
pub(super) fn siblings(records: &[Value], except: Option<&str>) -> Vec<(String, String)> {
    records
        .iter()
        .filter(|record| record["id"].as_str() != except)
        .filter_map(|record| {
            Some((
                record["id"].as_str()?.to_owned(),
                record["content"]["position"].as_str()?.to_owned(),
            ))
        })
        .collect()
}

pub(super) fn timezone(tx: &Transaction<'_>) -> Result<String> {
    project::read_config(tx)?["analytics"]["timezone"]
        .as_str()
        .map(str::to_owned)
        .ok_or_else(|| Error::Invalid("Project has no timezone.".to_owned()))
}

/// Runs a write that places a folder or a dashboard among its siblings again,
/// from a fresh snapshot, when another write took its place first: the place
/// is worked out before the writer, which rechecks it (`validate_state`).
/// Writes go one at a time, so each round lets at least one of those placing
/// together through; a few rounds settle any that a person or a script makes.
pub(crate) fn placing<T>(mut write: impl FnMut() -> Result<T>) -> Result<T> {
    const ATTEMPTS: usize = 8;
    let mut attempts = 1;
    loop {
        match write() {
            Err(Error::RevisionConflict) if attempts < ATTEMPTS => attempts += 1,
            result => return result,
        }
    }
}

/// What a new smart folder holds besides its title and place.
#[derive(Clone)]
pub(crate) struct NewFolder {
    pub(crate) title: String,
    pub(crate) query: Value,
    pub(crate) calendar_field: Option<String>,
    pub(crate) template_id: Option<String>,
    pub(crate) placement: Placement,
}

/// A new smart folder and its Overview, a dashboard inside it listing its
/// notes, which it opens on; both in one write.
pub(crate) fn create_folder(
    store: &Store,
    folder: &NewFolder,
    activity_day: &str,
) -> Result<(Value, Value)> {
    placing(|| create_folder_once(store, folder.clone(), activity_day))
}

fn create_folder_once(
    store: &Store,
    folder: NewFolder,
    activity_day: &str,
) -> Result<(Value, Value)> {
    let (position, zone) = store.read(|tx| {
        let position = folders::place(
            &folder.placement,
            &siblings(&active(tx, "smart_folder")?, None),
        )
        .map_err(Error::Invalid)?;
        Ok((position, timezone(tx)?))
    })?;
    let (folder, overview) = commands::with_authoring_values(|values| {
        let id = values.next_id()?;
        let overview = crate::domain::project::dashboards::overview(
            &id,
            &folders::place(&Placement::Last, &[])?,
            &zone,
            values,
        )?;
        let mut content = json!({"query": folder.query, "position": position, "defaultDashboardId": overview["id"]});
        if let Some(field) = folder.calendar_field {
            content["calendarField"] = json!(field);
        }
        if let Some(id) = folder.template_id {
            content["templateId"] = json!(id);
        }
        let folder = crate::domain::project::assemble::assemble_item(
            &json!({"id": id, "meta": {"type": "smart_folder", "state": "active", "title": folder.title.trim()}, "content": content}),
            None,
            &zone,
            values,
        )?;
        Ok::<_, String>((folder, overview))
    })
    .map_err(Error::Invalid)?;
    let changes = [
        mutations::PreparedChange::new(folder.clone(), None)?,
        mutations::PreparedChange::new(overview.clone(), None)?,
    ];
    let activity_day = activity_day.to_owned();
    let written = (folder.clone(), overview.clone());
    store.write(move |tx| {
        mutations::apply(tx, &changes, &[], Some(&activity_day))?;
        // The Overview is inside the folder, which opens on it, as any
        // local write of either needs.
        commands::validate_state(tx, None, &overview)?;
        commands::validate_state(tx, None, &folder)?;
        Ok(())
    })?;
    Ok(written)
}

/// Changes to a smart folder; `None` leaves a field as it is.
#[derive(Clone, Default)]
pub(crate) struct FolderChange {
    pub(crate) title: Option<String>,
    pub(crate) query: Option<Value>,
    /// The dashboard it opens on, one inside it; cleared, its first.
    pub(crate) default_dashboard_id: FieldChange<String>,
    pub(crate) calendar_field: FieldChange<String>,
    pub(crate) template_id: FieldChange<String>,
    pub(crate) placement: Option<Placement>,
}

pub(crate) fn update_folder(
    store: &Store,
    id: &str,
    expected: &str,
    change: FolderChange,
    activity_day: &str,
) -> Result<Value> {
    if change.placement.is_none() {
        return update_folder_once(store, id, expected, change, activity_day);
    }
    placing(|| update_folder_once(store, id, expected, change.clone(), activity_day))
}

fn update_folder_once(
    store: &Store,
    id: &str,
    expected: &str,
    change: FolderChange,
    activity_day: &str,
) -> Result<Value> {
    let (previous, position) = store.read(|tx| {
        let previous = item::read(tx, id, true)?
            .filter(|value| value["meta"]["type"] == "smart_folder")
            .ok_or(Error::NotFound)?;
        let position = change
            .placement
            .as_ref()
            .map(|placement| {
                folders::place(placement, &siblings(&active(tx, "smart_folder")?, Some(id)))
                    .map_err(Error::Invalid)
            })
            .transpose()?;
        Ok((previous, position))
    })?;
    let mut content = previous["content"].clone();
    if let Some(query) = change.query {
        content["query"] = query;
    }
    if let Some(position) = position {
        content["position"] = json!(position);
    }
    change
        .default_dashboard_id
        .apply(&mut content, "defaultDashboardId");
    change.calendar_field.apply(&mut content, "calendarField");
    change.template_id.apply(&mut content, "templateId");
    let mut meta = Map::new();
    if let Some(title) = change.title {
        meta.insert("title".into(), json!(title.trim()));
    }
    commands::write(
        store,
        json!({"id": id, "meta": meta, "content": content}),
        Some(expected),
        activity_day,
    )
}

/// Archive a smart folder (with its dashboards) or a dashboard, as a new
/// revision.
pub(crate) fn archive(store: &Store, id: &str, kind: &str, expected: &str) -> Result<Value> {
    let current = store.read(|tx| item::read_header(tx, id))?;
    if !current.is_some_and(|header| header.value["meta"]["type"] == kind) {
        return Err(Error::NotFound);
    }
    commands::metadata(
        store,
        id,
        Some(expected),
        Map::from_iter([("state".into(), json!("archived"))]),
        true,
    )
}
