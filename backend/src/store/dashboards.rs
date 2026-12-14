// SPDX-License-Identifier: MPL-2.0
// Copyright (c) 2023–2026 BluInk

//! Dashboards and the start page. Writes go through the ordinary canonical
//! writer, which checks that a dashboard is inside an active folder and that
//! the folders and targets new widgets name are active.
use rusqlite::{OptionalExtension, Transaction};
use serde_json::{Map, Value, json};

use super::{Error, Result, Store, commands, folders, item, project};
use crate::domain::project::config::{StartPage, StartPageKind};
use crate::domain::project::folders::{FieldChange, Placement, place};

/// The page `/` opens: the project's start page while it names an active
/// folder or dashboard; otherwise All notes' first active dashboard by
/// place, or All notes itself when it has none.
pub(crate) fn start_page(tx: &Transaction<'_>, config: &Value) -> Result<StartPage> {
    if let Some(page) = StartPage::read(config)
        && is_active(tx, &page.id, page.kind.item_type())?
    {
        return Ok(page);
    }
    let all_notes = folders::require_all_notes(tx)?;
    let first: Option<String> = tx
        .prepare_cached(
            "SELECT i.uuid FROM item i JOIN item_body b ON b.item_id=i.id
             WHERE i.type='dashboard' AND i.state='active'
             AND json_extract(b.content_json,'$.folderId')=?1
             ORDER BY json_extract(b.content_json,'$.position'), i.uuid LIMIT 1",
        )?
        .query_row([&all_notes], |row| row.get(0))
        .optional()?;
    Ok(first.map_or(
        StartPage {
            kind: StartPageKind::Folder,
            id: all_notes,
        },
        |id| StartPage {
            kind: StartPageKind::Dashboard,
            id,
        },
    ))
}

fn is_active(tx: &Transaction<'_>, id: &str, kind: &str) -> Result<bool> {
    Ok(tx
        .prepare_cached(
            "SELECT EXISTS(SELECT 1 FROM item WHERE uuid=?1 AND type=?2 AND state='active')",
        )?
        .query_row([id, kind], |row| row.get(0))?)
}

/// A folder's active dashboards, by place.
fn folder_dashboards(tx: &Transaction<'_>, folder: &str) -> Result<Vec<Value>> {
    Ok(folders::active(tx, "dashboard")?
        .into_iter()
        .filter(|dashboard| dashboard["content"]["folderId"] == folder)
        .collect())
}

/// What a new dashboard holds besides its place among its folder's.
#[derive(Clone)]
pub(crate) struct NewDashboard {
    pub(crate) folder_id: String,
    pub(crate) title: String,
    pub(crate) description: Option<String>,
    pub(crate) widgets: Value,
    pub(crate) placement: Placement,
}

pub(crate) fn create_dashboard(
    store: &Store,
    dashboard: &NewDashboard,
    activity_day: &str,
) -> Result<Value> {
    folders::placing(|| create_dashboard_once(store, dashboard.clone(), activity_day))
}

fn create_dashboard_once(
    store: &Store,
    dashboard: NewDashboard,
    activity_day: &str,
) -> Result<Value> {
    let position = store.read(|tx| {
        place(
            &dashboard.placement,
            &folders::siblings(&folder_dashboards(tx, &dashboard.folder_id)?, None),
        )
        .map_err(Error::Invalid)
    })?;
    let mut content = json!({"folderId": dashboard.folder_id, "position": position, "widgets": dashboard.widgets});
    if let Some(description) = dashboard.description {
        content["description"] = json!(description);
    }
    commands::write(
        store,
        json!({"meta": {"type": "dashboard", "state": "active", "title": dashboard.title.trim()}, "content": content}),
        None,
        activity_day,
    )
}

/// Changes to a dashboard; `None` and `Keep` leave a field as it is. New
/// widgets replace the old. A new folder moves the dashboard there, to the
/// placement given or last.
#[derive(Clone, Default)]
pub(crate) struct DashboardChange {
    pub(crate) folder_id: Option<String>,
    pub(crate) title: Option<String>,
    pub(crate) description: FieldChange<String>,
    pub(crate) widgets: Option<Value>,
    pub(crate) placement: Option<Placement>,
}

pub(crate) fn update_dashboard(
    store: &Store,
    id: &str,
    expected: &str,
    change: DashboardChange,
    activity_day: &str,
) -> Result<Value> {
    if change.placement.is_none() && change.folder_id.is_none() {
        return update_dashboard_once(store, id, expected, change, activity_day);
    }
    folders::placing(|| update_dashboard_once(store, id, expected, change.clone(), activity_day))
}

fn update_dashboard_once(
    store: &Store,
    id: &str,
    expected: &str,
    change: DashboardChange,
    activity_day: &str,
) -> Result<Value> {
    let (previous, folder, position) = store.read(|tx| {
        let previous = item::read(tx, id, true)?
            .filter(|value| value["meta"]["type"] == "dashboard")
            .ok_or(Error::NotFound)?;
        let current = previous["content"]["folderId"]
            .as_str()
            .ok_or_else(|| Error::corrupt("Dashboard has no folder."))?;
        let folder = change.folder_id.clone().filter(|folder| folder != current);
        let placement = match (&change.placement, &folder) {
            (Some(placement), _) => Some(placement.clone()),
            (None, Some(_)) => Some(Placement::Last),
            (None, None) => None,
        };
        let position = placement
            .map(|placement| {
                let siblings = folder_dashboards(tx, folder.as_deref().unwrap_or(current))?;
                place(&placement, &folders::siblings(&siblings, Some(id))).map_err(Error::Invalid)
            })
            .transpose()?;
        Ok((previous, folder, position))
    })?;
    let mut content = previous["content"].clone();
    if let Some(folder) = folder {
        content["folderId"] = json!(folder);
    }
    if let Some(widgets) = change.widgets {
        content["widgets"] = widgets;
    }
    if let Some(position) = position {
        content["position"] = json!(position);
    }
    change.description.apply(&mut content, "description");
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

/// Make an active smart folder or dashboard the start page.
pub(crate) fn set_start_page(store: &Store, page: StartPage) -> Result<()> {
    crate::domain::project::identity::ItemId::try_from(page.id.as_str()).map_err(Error::Invalid)?;
    store.write(move |tx| {
        if !is_active(tx, &page.id, page.kind.item_type())? {
            return Err(Error::Invalid(
                "Choose an active smart folder or dashboard as the start page.".to_owned(),
            ));
        }
        let mut config = project::read_config(tx)?;
        let value = serde_json::to_value(&page)?;
        if config["startPage"] == value {
            return Ok(());
        }
        config["startPage"] = value;
        let generation = tx.query_row(
            "SELECT content_generation FROM project_state WHERE singleton=1",
            [],
            |row| row.get(0),
        )?;
        crate::store::portable::PreparedDelta::new(
            Vec::new(),
            Vec::new(),
            vec![("bluink.json".to_owned(), Some(config))],
            Vec::new(),
            Vec::new(),
        )?
        .apply(tx, generation)?;
        Ok(())
    })
}
