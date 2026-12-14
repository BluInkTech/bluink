// SPDX-License-Identifier: MPL-2.0
// Copyright (c) 2023–2026 BluInk

//! Smart folders. The store's writer keeps their rules; these operations
//! read and write them as typed records.
use super::{
    Application,
    dashboards::DashboardRecord,
    error::{Result, internal_message},
};
use crate::domain::project::{
    folders::{FieldChange, FolderBuiltin, Placement},
    query::QueryDocument,
    types::Metadata,
};
use crate::store::{Store, folders};
use serde::{Deserialize, Serialize};
use serde_json::Value;

/// An active smart folder, with the dashboard it opens on.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
#[cfg_attr(test, derive(ts_rs::TS))]
pub(crate) struct SmartFolderRecord {
    pub(crate) id: String,
    pub(crate) version: String,
    pub(crate) title: String,
    /// The folder's appearance (icon, colour, cover, summary) beside its title.
    pub(crate) meta: Metadata,
    /// The folder's rules; empty on All notes.
    pub(crate) query: QueryDocument,
    pub(crate) position: String,
    /// The dashboard it opens on: the one it names while that is an active
    /// dashboard inside it, otherwise its first by place; absent when it has
    /// none.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub(crate) default_dashboard_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub(crate) calendar_field: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub(crate) template_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub(crate) builtin: Option<FolderBuiltin>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[cfg_attr(test, ts(optional_fields = nullable))]
pub(crate) struct CreateSmartFolderRequest {
    title: String,
    /// The folder's rules, without the active-page scope every folder has.
    query: QueryDocument,
    calendar_field: Option<String>,
    template_id: Option<String>,
    /// Where it goes among smart folders; last when absent.
    place: Option<Placement>,
}

/// A new folder, and its Overview: the dashboard inside it that it opens on.
#[derive(Debug, Serialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub(crate) struct FolderCreated {
    pub(crate) folder: SmartFolderRecord,
    pub(crate) dashboard: DashboardRecord,
}

/// Absent fields stay as they are; `null` clears an optional one. Clearing
/// the default dashboard opens the folder on its first.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub(crate) struct UpdateSmartFolderRequest {
    id: String,
    version: String,
    #[serde(default)]
    #[cfg_attr(test, ts(optional))]
    title: Option<String>,
    #[serde(default)]
    #[cfg_attr(test, ts(optional))]
    query: Option<QueryDocument>,
    /// An active dashboard inside the folder.
    #[serde(default, deserialize_with = "FieldChange::deserialize")]
    #[cfg_attr(test, ts(as = "Option<String>", optional = nullable))]
    default_dashboard_id: FieldChange<String>,
    #[serde(default, deserialize_with = "FieldChange::deserialize")]
    #[cfg_attr(test, ts(as = "Option<String>", optional = nullable))]
    calendar_field: FieldChange<String>,
    #[serde(default, deserialize_with = "FieldChange::deserialize")]
    #[cfg_attr(test, ts(as = "Option<String>", optional = nullable))]
    template_id: FieldChange<String>,
    #[serde(default)]
    #[cfg_attr(test, ts(optional))]
    place: Option<Placement>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub(crate) struct ArchiveRequest {
    pub(super) id: String,
    pub(super) version: String,
}

/// An archived record's new revision.
#[derive(Debug, Serialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub(crate) struct Archived {
    pub(super) id: String,
    pub(super) version: String,
}

pub(super) fn json<T: Serialize>(value: &T) -> Result<Value> {
    serde_json::to_value(value).map_err(|error| internal_message(error.to_string()))
}

pub(super) fn text(value: &Value, path: &[&str]) -> Result<String> {
    path.iter()
        .fold(value, |value, key| &value[*key])
        .as_str()
        .map(str::to_owned)
        .ok_or_else(|| internal_message(format!("Stored record has no {}.", path.join("."))))
}

/// `folder` as a record, its default resolved among `dashboards`, the active
/// dashboards by place.
fn folder_record(folder: &Value, dashboards: &[Value]) -> Result<SmartFolderRecord> {
    let content = crate::domain::project::folders::read_folder(&folder["content"])
        .map_err(internal_message)?;
    let inside: Vec<&str> = dashboards
        .iter()
        .filter(|dashboard| dashboard["content"]["folderId"] == folder["id"])
        .filter_map(|dashboard| dashboard["id"].as_str())
        .collect();
    let default_dashboard_id = crate::domain::project::folders::resolve_default(
        content.default_dashboard_id.as_deref(),
        &inside,
    )
    .map(str::to_owned);
    Ok(SmartFolderRecord {
        id: text(folder, &["id"])?,
        version: text(folder, &["revision"])?,
        title: text(folder, &["meta", "title"])?,
        meta: serde_json::from_value(folder["meta"].clone())
            .map_err(|error| internal_message(error.to_string()))?,
        query: content.query,
        position: content.position,
        default_dashboard_id,
        calendar_field: content.calendar_field,
        template_id: content.template_id,
        builtin: content.builtin,
    })
}

/// One active smart folder.
pub(super) fn read_folder_record(store: &Store, id: &str) -> Result<SmartFolderRecord> {
    let (folder, dashboards) = store.read(|tx| {
        let folder = crate::store::item::read(tx, id, true)?
            .filter(|value| {
                value["meta"]["type"] == "smart_folder" && value["meta"]["state"] == "active"
            })
            .ok_or(crate::store::Error::NotFound)?;
        Ok((folder, folders::active(tx, "dashboard")?))
    })?;
    folder_record(&folder, &dashboards)
}

impl Application {
    pub(crate) fn list_smart_folders(&self) -> Result<Vec<SmartFolderRecord>> {
        let _operation = self.begin_operation()?;
        let (records, dashboards) = self.database()?.read(|tx| {
            Ok((
                folders::active(tx, "smart_folder")?,
                folders::active(tx, "dashboard")?,
            ))
        })?;
        records
            .iter()
            .map(|folder| folder_record(folder, &dashboards))
            .collect()
    }

    /// Makes a folder and its Overview, the dashboard it opens on.
    pub(crate) fn create_smart_folder(
        &self,
        request: CreateSmartFolderRequest,
    ) -> Result<FolderCreated> {
        let _operation = self.begin_operation()?;
        let store = self.database()?;
        let (folder, dashboard) = folders::create_folder(
            &store,
            &folders::NewFolder {
                title: request.title,
                query: json(&request.query)?,
                calendar_field: request.calendar_field,
                template_id: request.template_id,
                placement: request.place.unwrap_or(Placement::Last),
            },
            &self.activity_date()?,
        )?;
        let id = text(&folder, &["id"])?;
        Ok(FolderCreated {
            folder: read_folder_record(&store, &id)?,
            dashboard: super::dashboards::read_dashboard_record(
                &store,
                &text(&dashboard, &["id"])?,
            )?,
        })
    }

    pub(crate) fn update_smart_folder(
        &self,
        request: UpdateSmartFolderRequest,
    ) -> Result<SmartFolderRecord> {
        let _operation = self.begin_operation()?;
        let store = self.database()?;
        folders::update_folder(
            &store,
            &request.id,
            &request.version,
            folders::FolderChange {
                title: request.title,
                query: request.query.as_ref().map(json).transpose()?,
                default_dashboard_id: request.default_dashboard_id,
                calendar_field: request.calendar_field,
                template_id: request.template_id,
                placement: request.place,
            },
            &self.activity_date()?,
        )?;
        read_folder_record(&store, &request.id)
    }

    /// Archives a smart folder with the dashboards inside it.
    pub(crate) fn archive_smart_folder(&self, request: ArchiveRequest) -> Result<Archived> {
        self.archive(request, "smart_folder")
    }

    pub(super) fn archive(&self, request: ArchiveRequest, kind: &str) -> Result<Archived> {
        let _operation = self.begin_operation()?;
        let item = folders::archive(
            self.database()?.as_ref(),
            &request.id,
            kind,
            &request.version,
        )?;
        Ok(Archived {
            id: request.id,
            version: text(&item, &["revision"])?,
        })
    }
}
