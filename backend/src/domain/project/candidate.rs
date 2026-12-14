// SPDX-License-Identifier: MPL-2.0
// Copyright (c) 2023–2026 BluInk

//! Relationship validation over captured candidates, shared by restore and merge.
//! This module never consults live paths or the current search index.
use crate::domain::project::{
    config,
    envelope::ItemEnvelope,
    item, named_items,
    properties::ValidatedDeclaration,
    snippets, task,
    types::{ItemState, ItemType},
};
use rayon::prelude::*;
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};

#[derive(
    Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, serde::Deserialize, serde::Serialize,
)]
#[serde(rename_all = "snake_case")]
pub(crate) enum NamedKind {
    Label,
    Property,
    Snippet,
}

impl NamedKind {
    pub(crate) const fn as_str(self) -> &'static str {
        match self {
            Self::Label => "label",
            Self::Property => "property",
            Self::Snippet => "snippet",
        }
    }
    pub(crate) fn parse(kind: &str) -> Option<Self> {
        match kind {
            "label" => Some(Self::Label),
            "property" => Some(Self::Property),
            "snippet" => Some(Self::Snippet),
            _ => None,
        }
    }
    pub(crate) const fn protect_archived_owners(self) -> bool {
        matches!(self, Self::Snippet)
    }
}

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, serde::Deserialize, serde::Serialize)]
#[serde(tag = "kind", content = "target", rename_all = "snake_case")]
pub(crate) enum Dependency {
    Named { kind: NamedKind, key: String },
    Item(String),
}

impl Dependency {
    pub(crate) fn named(kind: NamedKind, key: &str) -> Self {
        Self::Named {
            kind,
            key: key.to_owned(),
        }
    }
    pub(crate) fn target_id(&self) -> String {
        match self {
            Self::Named { kind, key } => named_items::id(kind.as_str(), key),
            Self::Item(id) => id.clone(),
        }
    }
    /// The type of the declaration this dependency needs active, if it names one.
    pub(crate) const fn declaration_type(&self) -> Option<&'static str> {
        match self {
            Self::Named { kind, .. } => Some(kind.as_str()),
            Self::Item(_) => None,
        }
    }
    /// How messages name the dependency: a declaration's key or an item's ID.
    pub(crate) fn name(&self) -> &str {
        match self {
            Self::Named { key, .. } => key,
            Self::Item(id) => id,
        }
    }
}

/// Identifies the affected field's owner and its constraint, so the next merge
/// layer can form dependency groups without parsing diagnostic text.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) struct Violation {
    pub(crate) owner: String,
    pub(crate) dependency: Dependency,
    pub(crate) message: String,
}

impl std::fmt::Display for Violation {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Item {}: {}", self.owner, self.message)
    }
}

struct Target {
    kind: ItemType,
    state: ItemState,
}

/// Small captured summaries, not a second search index or cache of live state.
#[derive(Default)]
pub(crate) struct Catalogue {
    targets: BTreeMap<String, Target>,
    declarations: BTreeMap<String, ValidatedDeclaration>,
    /// Active All notes folders observed with their content.
    all_notes: BTreeSet<String>,
}

/// What the catalogue keeps of one validated item.
struct Observed {
    kind: ItemType,
    state: ItemState,
    all_notes: bool,
    declaration: Option<(String, ValidatedDeclaration)>,
}

/// Validates one item on its own and keeps what the catalogue needs of it.
fn observed(id: &str, value: &Value) -> Result<Observed, String> {
    item::validate_item(value, id)?;
    let envelope = ItemEnvelope::read(value, id)?;
    let active = envelope.state == ItemState::Active;
    let declaration = if envelope.kind == ItemType::Property && active {
        let key = envelope.content["key"]
            .as_str()
            .ok_or("Property has no key")?;
        Some((
            key.to_owned(),
            ValidatedDeclaration::read(envelope.content)?,
        ))
    } else {
        None
    };
    Ok(Observed {
        kind: envelope.kind,
        state: envelope.state,
        all_notes: envelope.kind == ItemType::SmartFolder
            && active
            && envelope.content.get("builtin").is_some(),
        declaration,
    })
}

impl Catalogue {
    pub(crate) fn observe(&mut self, id: &str, value: &Value) -> Result<(), String> {
        self.add(id, observed(id, value)?)
    }

    fn add(&mut self, id: &str, observed: Observed) -> Result<(), String> {
        if observed.all_notes {
            self.all_notes.insert(id.to_owned());
        }
        let (key, declaration) = observed.declaration.unzip();
        self.observe_summary(
            id,
            observed.kind,
            observed.state,
            key.as_deref().zip(declaration),
        )
    }

    /// Database snapshots already contain validated canonical items. Relationships
    /// need only their typed state and small property definitions, never prose.
    pub(crate) fn observe_summary(
        &mut self,
        id: &str,
        kind: ItemType,
        state: ItemState,
        declaration: Option<(&str, ValidatedDeclaration)>,
    ) -> Result<(), String> {
        if self.targets.contains_key(id) {
            return Err(format!("Duplicate candidate identity: {id}"));
        }
        if let Some((key, declaration)) = declaration {
            self.declarations.insert(key.to_owned(), declaration);
        }
        self.targets.insert(id.to_owned(), Target { kind, state });
        Ok(())
    }

    /// A complete candidate has exactly one active All notes folder. The
    /// start page needs no check: a missing one falls back to All notes.
    pub(crate) fn all_notes(&self) -> Result<(), String> {
        if self.all_notes.len() == 1 {
            Ok(())
        } else {
            Err("A project needs exactly one active All notes folder.".into())
        }
    }

    pub(crate) fn check(&self, value: &Value) -> Result<Vec<Violation>, String> {
        let mut keys = BTreeSet::new();
        if matches!(value["meta"]["type"].as_str(), Some("page" | "template")) {
            snippets::validate_references_with(
                crate::domain::document::document_root(&value["content"]),
                |key| {
                    keys.insert(key.to_owned());
                    Ok(())
                },
            )?;
        }
        validate_relationships(
            value,
            &self.targets,
            &self.declarations,
            keys.iter().map(String::as_str),
        )
    }

    /// `value` may omit prose after canonical validation. References must have
    /// been projected from that exact captured item, before its body was dropped.
    pub(crate) fn check_captured(
        &self,
        value: &Value,
        references: &BTreeSet<Dependency>,
    ) -> Result<Vec<Violation>, String> {
        let snippets = references.iter().filter_map(|dependency| match dependency {
            Dependency::Named {
                kind: NamedKind::Snippet,
                key,
            } => Some(key.as_str()),
            _ => None,
        });
        validate_relationships(value, &self.targets, &self.declarations, snippets)
    }
}

/// Forward references whose canonical targets the relationship checker reads.
/// Free metadata and labels remain valid when no declaration has ever existed.
/// Tags are edges beside items, kept as references whatever their record.
pub(crate) fn dependencies(value: &Value) -> Result<BTreeSet<Dependency>, String> {
    let mut result = BTreeSet::new();
    for (key, value) in value["meta"]
        .as_object()
        .ok_or("Item metadata must be an object")?
    {
        if !value.is_null() {
            result.insert(Dependency::named(NamedKind::Property, key));
        }
    }
    if value["meta"]["type"] == "dashboard"
        && let Some(folder) = value["content"]["folderId"].as_str()
    {
        result.insert(Dependency::Item(folder.to_owned()));
    }
    if value["meta"]["type"] == "task"
        && let Some(owner) = value["content"]["noteId"].as_str()
    {
        result.insert(Dependency::Item(owner.to_owned()));
    }
    result.extend(publication_targets(value).into_iter().map(Dependency::Item));
    if matches!(value["meta"]["type"].as_str(), Some("page" | "template")) {
        let document = crate::domain::document::document_root(&value["content"]);
        for label in crate::domain::document::projection::project_document(document).labels {
            result.insert(Dependency::named(NamedKind::Label, &label));
        }
        snippets::validate_references_with(document, |key| {
            result.insert(Dependency::named(NamedKind::Snippet, key));
            Ok(())
        })?;
    }
    Ok(result)
}

/// Explicit publication pages, including section introductions. Dynamic
/// collection queries intentionally do not create stored membership edges.
pub(crate) fn publication_targets(value: &Value) -> BTreeSet<String> {
    fn outline(nodes: &Value, result: &mut BTreeSet<String>) {
        for node in nodes.as_array().into_iter().flatten() {
            for key in ["pageId", "introPageId"] {
                if let Some(id) = node[key].as_str() {
                    result.insert(id.to_owned());
                }
            }
            outline(&node["children"], result);
        }
    }
    let mut result = BTreeSet::new();
    if value["meta"]["type"] == "publication" {
        if let Some(id) = value["content"]["rootPageId"].as_str() {
            result.insert(id.to_owned());
        }
        outline(&value["content"]["outline"], &mut result);
    }
    result
}

/// Items read together, so a caller can parse a batch in parallel while only
/// one batch of documents is held at a time.
pub(crate) const VALIDATION_BATCH: usize = 128;

/// The source must be an immutable snapshot. Two passes retain only identities,
/// states and property declarations, never all page documents at once.
/// `read` returns a batch's items in the order asked; `first` is true on the
/// pass that collects identities, where a caller may check each item too.
pub(crate) fn validate<'a>(
    config: &Value,
    ids: &[&'a str],
    mut read: impl FnMut(&[&'a str], bool) -> Result<Vec<Value>, String>,
) -> Result<(), String> {
    config::parse_project_config(&serde_json::to_vec(config).map_err(|error| error.to_string())?)?;
    let mut read = |batch: &[&'a str], first| {
        let values = read(batch, first)?;
        if values.len() == batch.len() {
            Ok(values)
        } else {
            Err("A candidate read returned the wrong number of items".to_owned())
        }
    };
    // Items are checked in parallel within a batch and reported in order, so
    // the first problem found is the same however the work is split.
    let mut catalogue = Catalogue::default();
    for batch in ids.chunks(VALIDATION_BATCH) {
        let values = read(batch, true)?;
        // Consuming the values frees each parsed item on its worker.
        let observed = values
            .into_par_iter()
            .zip(batch)
            .map(|(value, id)| observed(id, &value))
            .collect::<Vec<_>>();
        for (id, observed) in batch.iter().zip(observed) {
            catalogue.add(id, observed?)?;
        }
    }
    catalogue.all_notes()?;
    for batch in ids.chunks(VALIDATION_BATCH) {
        let issues = read(batch, false)?
            .into_par_iter()
            .map(|value| catalogue.check(&value))
            .collect::<Vec<_>>();
        for issues in issues {
            if let Some(issue) = issues?.first() {
                return Err(issue.to_string());
            }
        }
    }
    Ok(())
}

fn validate_relationships<'a>(
    item: &Value,
    items: &BTreeMap<String, Target>,
    declarations: &BTreeMap<String, ValidatedDeclaration>,
    snippet_keys: impl Iterator<Item = &'a str>,
) -> Result<Vec<Violation>, String> {
    let owner = item["id"].as_str().ok_or("Item has no identity")?;
    let mut issues = Vec::new();
    let mut fail = |dependency, message| {
        issues.push(Violation {
            owner: owner.to_owned(),
            dependency,
            message,
        });
    };
    for (key, value) in item["meta"]
        .as_object()
        .ok_or("Item metadata must be an object")?
    {
        if !value.is_null()
            && let Some(declaration) = declarations.get(key)
            && let Err(message) = declaration.validate(value)
        {
            fail(Dependency::named(NamedKind::Property, key), message);
        }
    }
    // A dashboard is inside a smart folder, which is active while it is.
    if item["meta"]["type"] == "dashboard" {
        let id = item["content"]["folderId"]
            .as_str()
            .ok_or("A dashboard needs its smart folder")?;
        let message = match items.get(id) {
            Some(folder) if folder.kind != ItemType::SmartFolder => {
                Some("A dashboard must be inside a smart folder.")
            }
            Some(folder)
                if folder.state != ItemState::Active && item["meta"]["state"] == "active" =>
            {
                Some("An active dashboard needs an active smart folder.")
            }
            Some(_) => None,
            None => Some("A dashboard's smart folder does not exist."),
        };
        if let Some(message) = message {
            fail(Dependency::Item(id.to_owned()), message.into());
        }
    }
    if item["meta"]["type"] == "task" {
        let parent = item["content"]["noteId"]
            .as_str()
            .and_then(|id| items.get(id))
            .map(|parent| serde_json::json!({"meta":{"type":parent.kind,"state":parent.state}}));
        if let Err(message) = task::validate_owner(item, parent.as_ref()) {
            fail(
                Dependency::Item(
                    item["content"]["noteId"]
                        .as_str()
                        .ok_or("Task needs an owner")?
                        .to_owned(),
                ),
                message,
            );
        }
    }
    for key in snippet_keys {
        let message = match items.get(&named_items::id("snippet", key)) {
            None => Some(format!("Snippet {key} does not exist.")),
            Some(snippet) if snippet.kind != ItemType::Snippet => {
                Some(format!("Snippet {key} does not reference a snippet item."))
            }
            Some(snippet) if snippet.state != ItemState::Active => {
                Some(format!("Snippet {key} is archived."))
            }
            Some(_) => None,
        };
        if let Some(message) = message {
            fail(Dependency::named(NamedKind::Snippet, key), message);
        }
    }
    for id in publication_targets(item) {
        if !items
            .get(&id)
            .is_some_and(|target| target.kind == ItemType::Page)
        {
            fail(
                Dependency::Item(id),
                "Publication pages must reference existing pages.".into(),
            );
        }
    }
    // Folder templates, the start page, dashboard widget targets and authored note links
    // can outlive their targets. Canonical validation checks their shape;
    // export/open preflight keeps reporting unavailable targets after a restore.
    Ok(issues)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::store::commands::assemble_item;
    use serde_json::json;

    fn validate(config: &Value, items: &BTreeMap<String, Value>) -> Result<(), String> {
        let ids = items.keys().map(String::as_str).collect::<Vec<_>>();
        super::validate(config, &ids, |batch, _| {
            Ok(batch.iter().map(|id| items[*id].clone()).collect())
        })
    }

    fn project() -> (Value, BTreeMap<String, Value>) {
        let root = tempfile::tempdir().unwrap();
        let config = config::open_or_create_project(root.path(), "UTC").unwrap();
        let items = item::list_project_item_ids(root.path())
            .unwrap()
            .into_iter()
            .map(|id| {
                let value = crate::store::snapshots::read_project_item(root.path(), &id)
                    .unwrap()
                    .unwrap();
                (id, value)
            })
            .collect();
        (config, items)
    }

    fn page() -> Value {
        assemble_item(&json!({"meta":{"type":"page"},"content":{"document":{"type":"doc","content":[{"type":"paragraph"}]}}}), None, "UTC").unwrap()
    }

    fn insert(items: &mut BTreeMap<String, Value>, item: Value) -> String {
        let id = item["id"].as_str().unwrap().to_owned();
        items.insert(id.clone(), item);
        id
    }

    #[test]
    fn validates_the_complete_candidate_and_preserves_unknown_metadata() {
        let (config, mut items) = project();
        let mut note = page();
        note["meta"]["unknown_field"] = json!({"arbitrary":"extension"});
        let id = insert(&mut items, note);
        validate(&config, &items).unwrap();
        items.get_mut(&id).unwrap()["meta"]["priority"] = json!("not a number");
        assert!(validate(&config, &items).unwrap_err().contains("number"));
        items.get_mut(&id).unwrap()["meta"]["priority"] = json!(7);
        validate(&config, &items).unwrap();
        // The start page may go; All notes may not.
        items.remove(config["startPage"]["id"].as_str().unwrap());
        validate(&config, &items).unwrap();
        let all_notes = items
            .iter()
            .find(|(_, item)| item["content"]["builtin"] == "all_notes")
            .map(|(id, _)| id.clone())
            .unwrap();
        let folder = items.remove(&all_notes).unwrap();
        let dashboards: Vec<String> = items
            .iter()
            .filter(|(_, item)| item["content"]["folderId"] == folder["id"])
            .map(|(id, _)| id.clone())
            .collect();
        for dashboard in &dashboards {
            items.remove(dashboard);
        }
        assert!(validate(&config, &items).unwrap_err().contains("All notes"));
    }

    #[test]
    fn dashboards_need_their_smart_folder_active_while_they_are() {
        let (config, mut items) = project();
        let empty = json!({"version":1,"clauses":[],"sort":[]});
        let folder = assemble_item(&json!({"meta":{"type":"smart_folder","title":"Drafts"},"content":{"query":empty,"position":"r"}}), None, "UTC").unwrap();
        let folder_id = insert(&mut items, folder);
        let dashboard = assemble_item(&json!({"meta":{"type":"dashboard","title":"Review"},"content":{"folderId":folder_id,"position":"i","widgets":[]}}), None, "UTC").unwrap();
        let dashboard_id = insert(&mut items, dashboard);
        validate(&config, &items).unwrap();
        items.get_mut(&folder_id).unwrap()["meta"]["state"] = json!("archived");
        assert!(
            validate(&config, &items)
                .unwrap_err()
                .contains("active smart folder")
        );
        items.get_mut(&dashboard_id).unwrap()["meta"]["state"] = json!("archived");
        validate(&config, &items).unwrap();
        items.remove(&folder_id);
        assert!(
            validate(&config, &items)
                .unwrap_err()
                .contains("does not exist")
        );
        let page = insert(&mut items, page());
        items.get_mut(&dashboard_id).unwrap()["content"]["folderId"] = json!(page);
        assert!(
            validate(&config, &items)
                .unwrap_err()
                .contains("inside a smart folder")
        );
    }

    #[test]
    fn active_tasks_require_active_owners_and_archived_tasks_keep_their_owner() {
        let (config, mut items) = project();
        let id = insert(&mut items, page());
        let task = assemble_item(
            &json!({"meta":{"type":"task"},"content":{"noteId":id,"text":"Finish"}}),
            None,
            "UTC",
        )
        .unwrap();
        let task_id = insert(&mut items, task);
        validate(&config, &items).unwrap();
        items.get_mut(&id).unwrap()["meta"]["state"] = json!("archived");
        assert!(validate(&config, &items).is_err());
        items.get_mut(&task_id).unwrap()["meta"]["state"] = json!("archived");
        validate(&config, &items).unwrap();
        items.remove(&id);
        assert!(validate(&config, &items).is_err());
    }

    #[test]
    fn snippet_checks_use_overlay_targets_instead_of_live_files() {
        let (config, mut items) = project();
        let snippet_id = named_items::id("snippet", "reference");
        let snippet = assemble_item(&json!({"id":snippet_id,"meta":{"type":"snippet"},"content":{"key":"reference","paragraph":{"type":"paragraph"}}}), None, "UTC").unwrap();
        insert(&mut items, snippet);
        let note = assemble_item(&json!({"meta":{"type":"page"},"content":{"document":{"type":"doc","content":[{"type":"embed","attrs":{"snippetId":"reference"}}]}}}), None, "UTC").unwrap();
        insert(&mut items, note);
        validate(&config, &items).unwrap();
        items.get_mut(&snippet_id).unwrap()["meta"]["state"] = json!("archived");
        assert!(validate(&config, &items).unwrap_err().contains("archived"));
        items.get_mut(&snippet_id).unwrap()["meta"]["state"] = json!("active");
        let mut wrong_target = page();
        wrong_target["id"] = json!(snippet_id);
        items.insert(snippet_id, wrong_target);
        assert!(
            validate(&config, &items)
                .unwrap_err()
                .contains("snippet item")
        );
    }

    /// The demo generator's portable output must stay a project this backend
    /// accepts, so the two never drift apart.
    #[test]
    fn the_demo_parity_project_is_a_valid_candidate() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../demo-data-generator/fixtures/parity/expected");
        // The demo generator is private: the public source has no generator
        // to drift from, so there is nothing to check there.
        if !root.exists() {
            return;
        }
        let config: Value =
            serde_json::from_slice(&std::fs::read(root.join("bluink.json")).unwrap()).unwrap();
        let mut items = BTreeMap::new();
        for bucket in std::fs::read_dir(root.join("items")).unwrap() {
            for file in std::fs::read_dir(bucket.unwrap().path()).unwrap() {
                let item: Value =
                    serde_json::from_slice(&std::fs::read(file.unwrap().path()).unwrap()).unwrap();
                insert(&mut items, item);
            }
        }
        validate(&config, &items).unwrap();
        assert_eq!(config["startPage"]["kind"], "dashboard");
        let start = &items[config["startPage"]["id"].as_str().unwrap()];
        assert_eq!(start["meta"]["type"], "dashboard");
        assert_eq!(start["meta"]["title"], "Today");
        let all_notes = items
            .values()
            .find(|item| item["content"]["builtin"] == "all_notes")
            .unwrap();
        assert_eq!(start["content"]["folderId"], all_notes["id"]);
        assert!(items.values().all(|item| item["meta"]["type"] != "view"));
        // Every folder opens on a dashboard inside it, and every dashboard is
        // inside a folder.
        for item in items.values() {
            match item["meta"]["type"].as_str() {
                Some("smart_folder") => {
                    assert!(item["content"].get("layout").is_none());
                    let default = &items[item["content"]["defaultDashboardId"].as_str().unwrap()];
                    assert_eq!(default["meta"]["type"], "dashboard");
                    assert_eq!(default["content"]["folderId"], item["id"]);
                }
                Some("dashboard") => {
                    let folder = &items[item["content"]["folderId"].as_str().unwrap()];
                    assert_eq!(folder["meta"]["type"], "smart_folder");
                }
                _ => {}
            }
        }
    }
}
