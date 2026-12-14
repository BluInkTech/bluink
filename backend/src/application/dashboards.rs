// SPDX-License-Identifier: MPL-2.0
// Copyright (c) 2023–2026 BluInk

//! Dashboards, as typed records. The store's writer keeps their rules: a
//! dashboard is inside an active folder, and the folders and targets new
//! widgets name are active.
use super::{
    Application,
    error::{Result, internal_message, invalid_request},
    folders::{ArchiveRequest, Archived, json, text},
};
use crate::domain::project::{
    folders::{FieldChange, Placement},
    types::{ItemState, Metadata},
    widgets::DashboardWidget,
};
use crate::store::{Store, dashboards, folders};
use serde::{Deserialize, Serialize};
use serde_json::Value;

/// A dashboard with its widgets.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
#[cfg_attr(test, derive(ts_rs::TS))]
pub(crate) struct DashboardRecord {
    pub(crate) id: String,
    pub(crate) version: String,
    /// An archived dashboard is shown as missing where a link names it.
    pub(crate) state: ItemState,
    /// The smart folder it is inside, which its widgets draw on unless they
    /// name another.
    pub(crate) folder_id: String,
    pub(crate) title: String,
    /// The dashboard's appearance (icon, colour, cover, summary) beside its title.
    pub(crate) meta: Metadata,
    /// Its place among its folder's dashboards.
    pub(crate) position: String,
    /// One line saying what the dashboard is for.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub(crate) description: Option<String>,
    pub(crate) widgets: Vec<DashboardWidget>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[cfg_attr(test, ts(optional_fields = nullable))]
pub(crate) struct CreateDashboardRequest {
    /// The active smart folder it goes inside.
    folder_id: String,
    title: String,
    description: Option<String>,
    /// Its widgets; none when absent.
    widgets: Option<Vec<DashboardWidget>>,
    /// Where it goes among the folder's dashboards; last when absent.
    place: Option<Placement>,
}

/// Absent fields stay as they are; `null` clears the description. New
/// widgets replace the old. Another `folderId` moves the dashboard into that
/// active folder, to `place` among its dashboards or last; otherwise `place`
/// moves it among its own folder's.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub(crate) struct UpdateDashboardRequest {
    id: String,
    version: String,
    #[serde(default)]
    #[cfg_attr(test, ts(optional))]
    folder_id: Option<String>,
    #[serde(default)]
    #[cfg_attr(test, ts(optional))]
    title: Option<String>,
    #[serde(default, deserialize_with = "FieldChange::deserialize")]
    #[cfg_attr(test, ts(as = "Option<String>", optional = nullable))]
    description: FieldChange<String>,
    #[serde(default)]
    #[cfg_attr(test, ts(optional))]
    widgets: Option<Vec<DashboardWidget>>,
    #[serde(default)]
    #[cfg_attr(test, ts(optional))]
    place: Option<Placement>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub(crate) struct ReadDashboardRequest {
    id: String,
}

pub(super) fn dashboard_record(dashboard: &Value) -> Result<DashboardRecord> {
    let content = crate::domain::project::dashboards::read_dashboard(&dashboard["content"])
        .map_err(internal_message)?;
    Ok(DashboardRecord {
        id: text(dashboard, &["id"])?,
        version: text(dashboard, &["revision"])?,
        state: serde_json::from_value(dashboard["meta"]["state"].clone())
            .map_err(|error| internal_message(error.to_string()))?,
        folder_id: content.folder_id,
        title: text(dashboard, &["meta", "title"])?,
        meta: serde_json::from_value(dashboard["meta"].clone())
            .map_err(|error| internal_message(error.to_string()))?,
        position: content.position,
        description: content.description,
        widgets: content.widgets,
    })
}

/// One dashboard, active or archived.
pub(super) fn read_dashboard_record(store: &Store, id: &str) -> Result<DashboardRecord> {
    let dashboard = store
        .read(|tx| crate::store::item::read(tx, id, true))?
        .filter(|item| item["meta"]["type"] == "dashboard")
        .ok_or(crate::store::Error::NotFound)?;
    dashboard_record(&dashboard)
}

#[expect(
    clippy::needless_pass_by_value,
    reason = "RPC dispatch takes ownership of each decoded request."
)]
impl Application {
    /// The active dashboards, each naming its folder, in their order within
    /// their folders.
    pub(crate) fn list_dashboards(&self) -> Result<Vec<DashboardRecord>> {
        let _operation = self.begin_operation()?;
        self.database()?
            .read(|tx| folders::active(tx, "dashboard"))?
            .iter()
            .map(dashboard_record)
            .collect()
    }

    /// A dashboard, active or archived; none when it does not exist.
    pub(crate) fn read_dashboard(
        &self,
        request: ReadDashboardRequest,
    ) -> Result<Option<DashboardRecord>> {
        let _operation = self.begin_operation()?;
        if !crate::domain::project::identity::is_item_id(&request.id) {
            return Err(invalid_request("Choose a dashboard by its ID."));
        }
        self.database()?
            .read(|tx| crate::store::item::read(tx, &request.id, true))?
            .filter(|item| item["meta"]["type"] == "dashboard")
            .as_ref()
            .map(dashboard_record)
            .transpose()
    }

    pub(crate) fn create_dashboard(
        &self,
        request: CreateDashboardRequest,
    ) -> Result<DashboardRecord> {
        let _operation = self.begin_operation()?;
        let item = dashboards::create_dashboard(
            self.database()?.as_ref(),
            &dashboards::NewDashboard {
                folder_id: request.folder_id,
                title: request.title,
                description: request.description,
                widgets: json(&request.widgets.unwrap_or_default())?,
                placement: request.place.unwrap_or(Placement::Last),
            },
            &self.activity_date()?,
        )?;
        dashboard_record(&item)
    }

    pub(crate) fn update_dashboard(
        &self,
        request: UpdateDashboardRequest,
    ) -> Result<DashboardRecord> {
        let _operation = self.begin_operation()?;
        let item = dashboards::update_dashboard(
            self.database()?.as_ref(),
            &request.id,
            &request.version,
            dashboards::DashboardChange {
                folder_id: request.folder_id,
                title: request.title,
                description: request.description,
                widgets: request.widgets.as_ref().map(json).transpose()?,
                placement: request.place,
            },
            &self.activity_date()?,
        )?;
        dashboard_record(&item)
    }

    /// Archives a dashboard.
    pub(crate) fn archive_dashboard(&self, request: ArchiveRequest) -> Result<Archived> {
        self.archive(request, "dashboard")
    }
}
