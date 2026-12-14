// SPDX-License-Identifier: MPL-2.0
// Copyright (c) 2023–2026 BluInk
//! CLI history and sync actions select existing versioning operations; their
//! policies stay in the same application methods and store used by the browser.
use super::{Application, CommandResult, Result, internal_message, invalid_request};
use crate::application::collections::EmptyRequest;
use crate::versioning::{
    model::{HistoryPreview, HistoryPreviewRequest, HistoryRestoreRequest},
    sync::model::{CloneProject, ConfigureSync},
};
use serde::Serialize;
use std::path::{Path, PathBuf};

/// A restore preview, or with the token from that preview, the restore itself.
pub(crate) struct RestoreRequest {
    pub(crate) checkpoint: String,
    pub(crate) item: Option<String>,
    pub(crate) confirm: Option<String>,
}

pub(crate) enum SyncRequest {
    Sync,
    Status,
    Connect {
        origin: String,
        create: bool,
    },
    Disconnect,
    Clone {
        origin: String,
        destination: PathBuf,
    },
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct ReviewedRestore {
    #[serde(flatten)]
    preview: HistoryPreview,
    review_token: String,
}

impl ReviewedRestore {
    fn new(preview: HistoryPreview) -> Result<Self> {
        // The SQLite generation survives CLI restarts and binds confirmation to
        // the exact project state that was presented for review.
        let review_token =
            crate::domain::project::submissions::hash(&preview).map_err(internal_message)?;
        Ok(Self {
            preview,
            review_token,
        })
    }
}

impl Application {
    pub(super) fn command_restore(&self, request: &RestoreRequest) -> Result<CommandResult> {
        let reviewed =
            ReviewedRestore::new(self.preview_history_restore(HistoryPreviewRequest {
                commit_id: request.checkpoint.clone(),
                item_id: request.item.clone(),
            })?)?;
        let Some(token) = &request.confirm else {
            return Ok(CommandResult::RestorePreview(reviewed));
        };
        if &reviewed.review_token != token {
            return Err(invalid_request(
                "Restore preview changed. Review a fresh preview before confirming.",
            ));
        }
        self.restore_history(HistoryRestoreRequest {
            commit_id: request.checkpoint.clone(),
            item_id: request.item.clone(),
            expected_head: reviewed.preview.expected_head,
            expected_generation: reviewed.preview.expected_generation,
        })
        .map(CommandResult::Restored)
    }

    pub(super) fn command_sync(&self, request: &SyncRequest) -> Result<CommandResult> {
        let status = match request {
            SyncRequest::Connect { origin, create } => self.configure_sync(ConfigureSync {
                access: None,
                origin: Some(origin.clone()),
                create: Some(*create),
            })?,
            SyncRequest::Status => self.read_sync_status(EmptyRequest {})?,
            SyncRequest::Disconnect => self.configure_sync(ConfigureSync {
                access: None,
                origin: None,
                create: None,
            })?,
            SyncRequest::Sync => {
                let status = self.sync_project(EmptyRequest {})?;
                if let Some(error) = &status.error {
                    return Err(invalid_request(error.clone()));
                }
                status
            }
            SyncRequest::Clone {
                origin,
                destination,
            } => return self.command_clone(origin, destination),
        };
        Ok(CommandResult::Sync(status))
    }

    pub(super) fn command_clone(&self, origin: &str, destination: &Path) -> Result<CommandResult> {
        super::require_absolute(destination)?;
        let destination = destination
            .to_str()
            .ok_or_else(|| invalid_request("Destination path must be valid Unicode"))?
            .to_owned();
        self.history
            .clone_project(&CloneProject {
                access: None,
                origin: origin.to_owned(),
                destination,
            })
            .map(CommandResult::Cloned)
            .map_err(invalid_request)
    }
}
