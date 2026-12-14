// SPDX-License-Identifier: MPL-2.0
// Copyright (c) 2023–2026 BluInk

use crate::domain::project::identity::is_item_id;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
#[cfg(test)]
use std::path::Path;

pub(crate) const PROJECT_FORMAT_VERSION: u64 = 20;

/// The page `/` opens: a smart folder or a dashboard, as `startPage` in
/// `bluink.json` names it.
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub(crate) struct StartPage {
    pub(crate) kind: StartPageKind,
    pub(crate) id: String,
}

#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
#[cfg_attr(test, derive(ts_rs::TS))]
pub(crate) enum StartPageKind {
    Folder,
    Dashboard,
}

impl StartPageKind {
    /// The item type a start page of this kind names.
    pub(crate) const fn item_type(self) -> &'static str {
        match self {
            Self::Folder => "smart_folder",
            Self::Dashboard => "dashboard",
        }
    }
}

impl StartPage {
    /// The start page a project's settings name, when they name a valid one.
    pub(crate) fn read(config: &Value) -> Option<Self> {
        serde_json::from_value::<Self>(config.get("startPage")?.clone())
            .ok()
            .filter(|page| is_item_id(&page.id))
    }
}

/// Project defaults that Bluink requires for built-in behavior. This is kept
/// separate from the set seeded into a new project: `kind` is a useful default
/// declaration, but remains an ordinary project property that can be removed.
const REQUIRED_BUILTIN_PROPERTY_KEYS: &[&str] = &[
    "status",
    "priority",
    "start_date",
    "due_date",
    "journal_date",
    "completed_at",
    "progress",
    "lang",
    "color",
    "image",
    "word_target",
];

#[must_use]
pub(crate) fn is_required_builtin_property(key: &str) -> bool {
    REQUIRED_BUILTIN_PROPERTY_KEYS.contains(&key)
}

pub(crate) fn default_user_properties() -> Vec<Value> {
    vec![
        json!({"key":"kind","valueType":"select","options":["article","brief","culture","history","person","place","science","technology"]}),
        json!({"key":"status","valueType":"select","options":["draft","final","review"]}),
        json!({"key":"priority","valueType":"number"}),
        json!({"key":"start_date","valueType":"date"}),
        json!({"key":"due_date","valueType":"date"}),
        json!({"key":"journal_date","valueType":"date"}),
        json!({"key":"completed_at","valueType":"timestamp"}),
        json!({"key":"progress","valueType":"number"}),
        json!({"key":"lang","valueType":"language"}),
        json!({"key":"color","valueType":"color"}),
        json!({"key":"image","valueType":"image"}),
        json!({"key":"word_target","valueType":"number"}),
    ]
}

pub(crate) fn parse_project_config(source: &[u8]) -> Result<Value, String> {
    let config: Value = serde_json::from_slice(source).map_err(|error| error.to_string())?;
    if config.get("format").and_then(Value::as_str) != Some("bluink-project")
        || config.get("formatVersion").and_then(Value::as_u64) != Some(PROJECT_FORMAT_VERSION)
    {
        return Err("Not a supported Bluink file project.".to_owned());
    }
    if !config
        .get("id")
        .and_then(Value::as_str)
        .is_some_and(is_item_id)
    {
        return Err("Project has an invalid ID.".to_owned());
    }
    if config.get("history").is_some() {
        return Err("Hourly history settings are not part of this project format.".to_owned());
    }
    let analytics = config
        .get("analytics")
        .ok_or("Project has no analytics settings.")?;
    if analytics
        .get("timezone")
        .and_then(Value::as_str)
        .and_then(|zone| crate::time::project_timezone(zone).ok())
        .is_none()
    {
        return Err("Project has invalid analytics settings.".to_owned());
    }
    // The start page names a folder or a dashboard; when it is gone, All
    // notes' first dashboard or All notes is shown instead, so only its shape
    // is checked here.
    if StartPage::read(&config).is_none() {
        return Err("Project needs a valid startPage.".to_owned());
    }
    Ok(config)
}
/// Seed a fixture with its chosen project identity and explicit item set.
#[cfg(test)]
pub(crate) fn create_project_config(root: &Path, config: Value) -> Result<(), String> {
    let bytes = serde_json::to_vec(&config).map_err(|error| error.to_string())?;
    parse_project_config(&bytes)?;
    let project_id =
        uuid::Uuid::parse_str(config["id"].as_str().ok_or("Missing project identity")?)
            .map_err(|error| error.to_string())?;
    let store = crate::store::Store::create(root, project_id).map_err(|error| error.to_string())?;
    crate::versioning::checkpoints::initialize(root).map_err(|error| error.to_string())?;
    store
        .write(move |tx| {
            crate::store::git::put_record(
                tx,
                "bluink.json",
                &config,
                &uuid::Uuid::now_v7().to_string(),
                0,
            )
        })
        .map_err(|error| error.to_string())
}

#[cfg(test)]
pub(crate) fn open_or_create_project(root: &Path, timezone: &str) -> Result<Value, String> {
    let starter: Value =
        serde_json::from_str(include_str!("../../../resources/workspace-starter.json"))
            .map_err(|error| error.to_string())?;
    crate::store::project::open_or_create(root, timezone, &starter)
        .map(|(_, config)| config)
        .map_err(|error| error.to_string())
}

#[cfg(test)]
mod tests {
    #[cfg(test)]
    use std::path::Path;

    use serde_json::json;

    use super::{create_project_config, open_or_create_project, parse_project_config};
    use crate::store::snapshots::read_project_config;

    #[test]
    fn reads_portable_project_fixture() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("test-fixtures/pdf-project");
        let config =
            parse_project_config(&std::fs::read(root.join("bluink.json")).unwrap()).unwrap();
        assert_eq!(config["formatVersion"], super::PROJECT_FORMAT_VERSION);
    }

    #[test]
    fn rejects_invalid_project_settings() {
        let mut config = json!({
                   "format": "bluink-project",
                   "formatVersion": 20,
                   "id": "01a0e2a7-d112-7829-b7d6-5f218a1341e0",
        "startPage":{"kind":"dashboard","id":"00000000-0000-7000-8000-000000000101"},
                   "analytics": {"timezone": "Europe/London"}
               });
        assert!(parse_project_config(&serde_json::to_vec(&config).unwrap()).is_ok());
        let mut folder = config.clone();
        folder["startPage"]["kind"] = json!("folder");
        assert!(parse_project_config(&serde_json::to_vec(&folder).unwrap()).is_ok());
        for page in [
            json!({"kind":"view","id":"00000000-0000-7000-8000-000000000101"}),
            json!({"kind":"folder","id":"home"}),
            json!({"kind":"folder"}),
            json!({"kind":"folder","id":"00000000-0000-7000-8000-000000000101","title":"x"}),
            json!("00000000-0000-7000-8000-000000000101"),
        ] {
            let mut invalid = config.clone();
            invalid["startPage"] = page;
            assert!(parse_project_config(&serde_json::to_vec(&invalid).unwrap()).is_err());
        }
        for obsolete in ["defaultWorkspaceId", "startViewId", "startDashboardId"] {
            let mut previous = config.clone();
            previous.as_object_mut().unwrap().remove("startPage");
            previous[obsolete] = json!("00000000-0000-7000-8000-000000000101");
            assert!(parse_project_config(&serde_json::to_vec(&previous).unwrap()).is_err());
        }
        config["history"]["interval"] = json!("2h");
        assert!(parse_project_config(&serde_json::to_vec(&config).unwrap()).is_err());
        config.as_object_mut().unwrap().remove("history");
        config["analytics"]["timezone"] = json!("Mars/Olympus");
        assert!(parse_project_config(&serde_json::to_vec(&config).unwrap()).is_err());
    }

    #[test]
    fn creates_config_once_starting_on_all_notes_today() {
        let temporary = tempfile::tempdir().unwrap();
        let root = temporary.path().join("project");
        let config = open_or_create_project(&root, "Europe/London").unwrap();
        assert!(create_project_config(&root, config.clone()).is_err());
        assert_eq!(config["startPage"]["kind"], "dashboard");
        let today = crate::store::snapshots::read_project_item(
            &root,
            config["startPage"]["id"].as_str().unwrap(),
        )
        .unwrap()
        .unwrap();
        assert_eq!(today["meta"]["title"], "Today");
        assert_eq!(today["meta"]["type"], "dashboard");
        assert!(
            today["content"]["widgets"]
                .as_array()
                .is_some_and(|widgets| !widgets.is_empty())
        );
        let ids = crate::domain::project::item::list_project_item_ids(&root).unwrap();
        let all = ids
            .iter()
            .filter_map(|id| crate::store::snapshots::read_project_item(&root, id).unwrap())
            .find(|item| item["meta"]["type"] == "smart_folder")
            .unwrap();
        assert_eq!(all["meta"]["title"], "All notes");
        assert_eq!(all["content"]["builtin"], "all_notes");
        assert!(all["content"].get("layout").is_none());
        assert_eq!(all["content"]["defaultDashboardId"], today["id"]);
        assert_eq!(today["content"]["folderId"], all["id"]);
        let saved = read_project_config(&root).unwrap().unwrap();
        assert_eq!(saved, config);
        temporary.close().unwrap();
    }
}
