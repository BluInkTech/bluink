// SPDX-License-Identifier: MPL-2.0
// Copyright (c) 2023–2026 BluInk

use super::{
    Application,
    error::{Result, internal_message, invalid_request},
};
use crate::domain::project::config::StartPage;
use crate::domain::publication::{
    plan::PublicationFormat,
    theme::{self, ThemeSnapshot},
};
use serde::{Deserialize, Serialize};

/// What every screen needs to know about the open project.
#[derive(Debug, Serialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub(crate) struct ProjectContext {
    project_id: String,
    /// The built-in smart folder holding every note.
    all_notes_id: String,
    /// The page `/` opens: the chosen start page while it is active,
    /// otherwise All notes' first dashboard, or All notes when it has none.
    start_page: StartPage,
    /// The IANA time zone that decides which day a change counts for.
    timezone: String,
}

#[derive(Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct SetStartPageRequest {
    /// An active smart folder or dashboard.
    page: StartPage,
}

#[derive(Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct SetProjectTimezoneRequest {
    /// An IANA time zone name, such as Europe/London.
    timezone: String,
}

#[derive(Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
#[cfg_attr(test, ts(optional_fields = nullable))]
pub(crate) struct ReadThemeRequest {
    theme_id: String,
    format: String,
    overrides: Option<Box<crate::domain::publication::theme_format::Overrides>>,
}

impl Application {
    pub(crate) fn project_context(&self) -> Result<ProjectContext> {
        let _operation = self.begin_operation()?;
        self.project_context_snapshot()
    }
    fn project_context_snapshot(&self) -> Result<ProjectContext> {
        Ok(self.database()?.read(|tx| {
            let config = crate::store::project::read_config(tx)?;
            Ok(ProjectContext {
                project_id: config["id"]
                    .as_str()
                    .ok_or_else(|| crate::store::Error::corrupt("Project identity is missing."))?
                    .to_owned(),
                all_notes_id: crate::store::folders::require_all_notes(tx)?,
                start_page: crate::store::dashboards::start_page(tx, &config)?,
                timezone: config["analytics"]["timezone"]
                    .as_str()
                    .ok_or_else(|| crate::store::Error::corrupt("Project time zone is missing."))?
                    .to_owned(),
            })
        })?)
    }

    pub(crate) fn set_start_page(&self, request: SetStartPageRequest) -> Result<ProjectContext> {
        let _operation = self.begin_operation()?;
        crate::store::dashboards::set_start_page(self.database()?.as_ref(), request.page)?;
        self.project_context_snapshot()
    }

    pub(crate) fn set_project_timezone(
        &self,
        request: SetProjectTimezoneRequest,
    ) -> Result<ProjectContext> {
        let _operation = self.begin_operation()?;
        super::clock::timezone(&request.timezone)?;
        crate::store::project::set_timezone(self.database()?.as_ref(), request.timezone)?;
        self.project_context_snapshot()
    }

    pub(crate) fn read_theme(&self, request: ReadThemeRequest) -> Result<ThemeSnapshot> {
        let _operation = self.begin_operation()?;
        let format = PublicationFormat::parse(&request.format)
            .map_err(|_| invalid_request("Choose PDF, Word, HTML, or site as the theme target."))?;
        let mut snapshot =
            crate::export_jobs::theme::capture_theme(&self.root, &request.theme_id, format)
                .map_err(internal_message)?;
        if let Some(overrides) = request.overrides {
            theme::apply_theme_overrides(&mut snapshot, &overrides).map_err(invalid_request)?;
        }
        Ok(snapshot)
    }
}
