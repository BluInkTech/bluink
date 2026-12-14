// SPDX-License-Identifier: MPL-2.0
// Copyright (c) 2023–2026 BluInk
use serde::{Deserialize, Serialize};

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
#[cfg_attr(test, derive(ts_rs::TS))]
pub(crate) struct HistoryStatus {
    pub(crate) head: Option<String>,
    pub(crate) dirty: bool,
    pub(crate) last_checkpoint_at: Option<String>,
    pub(crate) error: Option<String>,
    pub(crate) local_only: bool,
}

#[derive(Debug, Clone, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub(crate) struct NamedVersion {
    pub(crate) id: String,
    pub(crate) title: String,
    pub(crate) item_id: Option<String>,
    pub(crate) commit_id: String,
}

/// What a commit records. Page History shows checkpoints in sessions and the
/// rest on rows of their own.
#[derive(Debug, Clone, Copy, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
#[cfg_attr(test, derive(ts_rs::TS))]
pub(crate) enum CommitKind {
    Checkpoint,
    Merge,
    Restore,
}

impl CommitKind {
    /// A merge has two parents and a restore names its source commit; every
    /// other commit Bluink writes is a checkpoint.
    pub(crate) fn of(commit: &git2::Commit<'_>) -> Self {
        if commit.parent_count() > 1 {
            Self::Merge
        } else if trailer(commit, "Bluink-Restored-From").is_some() {
            Self::Restore
        } else {
            Self::Checkpoint
        }
    }
}

/// One `Key: value` trailer line of a Bluink commit message.
pub(crate) fn trailer<'a>(commit: &'a git2::Commit<'_>, key: &str) -> Option<&'a str> {
    commit
        .message()
        .unwrap_or_default()
        .lines()
        .find_map(|line| line.strip_prefix(key)?.strip_prefix(": "))
}

pub(super) fn commit_device(commit: &git2::Commit<'_>) -> Option<String> {
    let id = trailer(commit, "Bluink-Device")?;
    crate::domain::project::identity::is_item_id(id).then(|| id.to_ascii_lowercase())
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
#[cfg_attr(test, derive(ts_rs::TS))]
pub(crate) struct HistoryEntry {
    pub(crate) id: String,
    pub(crate) message: String,
    pub(crate) created_at: String,
    pub(crate) named_versions: Vec<NamedVersion>,
    pub(crate) kind: CommitKind,
    /// The UUID of the device that wrote the commit.
    pub(crate) device: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub(crate) struct DeviceLabelsRequest {
    pub(crate) observed: Vec<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub(crate) struct NameDeviceRequest {
    pub(crate) id: String,
    pub(crate) name: String,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
#[cfg_attr(test, derive(ts_rs::TS))]
pub(crate) struct DeviceLabels {
    pub(crate) current_id: String,
    pub(crate) devices: Vec<DeviceLabel>,
}

#[derive(Debug, Serialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub(crate) struct DeviceLabel {
    pub(crate) id: String,
    pub(crate) name: Option<String>,
    pub(crate) number: Option<u32>,
}

#[derive(Debug, Serialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub(crate) struct HistoryPage {
    pub(crate) entries: Vec<HistoryEntry>,
    pub(crate) cursor: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub(crate) struct HistoryRequest {
    #[cfg_attr(test, ts(optional))]
    pub(crate) item_id: Option<String>,
    #[cfg_attr(test, ts(optional))]
    pub(crate) before: Option<String>,
    #[cfg_attr(test, ts(optional))]
    pub(crate) limit: Option<usize>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub(crate) struct NamedVersionRequest {
    pub(crate) request_id: String,
    pub(crate) title: String,
    #[cfg_attr(test, ts(optional))]
    pub(crate) item_id: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub(crate) struct HistoryPreviewRequest {
    pub(crate) commit_id: String,
    #[cfg_attr(test, ts(optional))]
    pub(crate) item_id: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub(crate) struct HistoryItemRequest {
    pub(crate) commit_id: String,
    pub(crate) item_id: String,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub(crate) struct HistoryClientActivityRequest {
    pub(crate) client_id: String,
    pub(crate) visible: bool,
}

#[derive(Debug, Serialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub(crate) struct HistoryClientActivity {
    pub(crate) accepted: bool,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub(crate) struct HistoryRestoreRequest {
    pub(crate) commit_id: String,
    #[cfg_attr(test, ts(optional))]
    pub(crate) item_id: Option<String>,
    pub(crate) expected_head: String,
    pub(crate) expected_generation: String,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "lowercase")]
#[cfg_attr(test, derive(ts_rs::TS))]
pub(crate) enum HistoryChange {
    Added,
    Changed,
    Removed,
}

#[derive(Debug, Serialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub(crate) struct HistoryItemChange {
    pub(crate) id: String,
    pub(crate) title: String,
    pub(crate) change: HistoryChange,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
#[cfg_attr(test, derive(ts_rs::TS))]
pub(crate) struct HistoryPreview {
    pub(crate) commit_id: String,
    pub(crate) item_id: Option<String>,
    pub(crate) expected_head: String,
    pub(crate) expected_generation: String,
    pub(crate) changed_items: Vec<HistoryItemChange>,
    pub(crate) changed_assets: usize,
    pub(crate) changed_settings: bool,
    pub(crate) changed_themes: usize,
    pub(crate) archived_tasks: Vec<String>,
}
