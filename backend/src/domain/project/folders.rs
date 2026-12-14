// SPDX-License-Identifier: MPL-2.0
// Copyright (c) 2023–2026 BluInk

//! Smart folders. A smart folder is a saved query with a title, a place among
//! smart folders and the dashboard it opens on, its default. All notes is the
//! built-in folder with no rules. Dashboards sit inside a folder (see
//! `dashboards`); rules between them (a dashboard's folder is active, a
//! folder's default is one of its own dashboards when written, archiving a
//! folder archives its dashboards) are kept by the store's writer.
use super::assemble::AuthoringValues;
use super::map::{MapEdges, MapGroupBy, MapMode};
use super::query::QueryDocument;
#[cfg(test)]
use super::types::ViewKind;
use super::types::{OpaqueJson, ViewBoardPresentation, ViewTablePresentation};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};
use std::collections::HashMap;

/// The longest title of a smart folder, a dashboard or a section's tab.
pub(crate) const TITLE_LENGTH: usize = 120;
/// The largest card design a layout stores, as JSON text.
const MAX_CARD_DESIGN_BYTES: usize = 16 * 1024;
/// The longest date field a folder's calendar or a calendar layout names.
const FIELD_LENGTH: usize = 128;

#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
#[cfg_attr(test, derive(ts_rs::TS))]
pub(crate) enum FolderBuiltin {
    AllNotes,
}

/// A smart folder's content. Its title is the item's `meta.title`.
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub(crate) struct SmartFolderContent {
    /// The folder's rules. Notes are implied: callers add the active-page scope.
    pub(crate) query: QueryDocument,
    /// Its place among smart folders (see `position`).
    pub(crate) position: String,
    /// The dashboard the folder opens on, one inside it. The reference is
    /// soft: while that dashboard is archived or elsewhere, the folder's
    /// first dashboard by place is its default (see `resolve_default`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub(crate) default_dashboard_id: Option<String>,
    /// The date property its calendar browses by, such as `meta.due_date`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub(crate) calendar_field: Option<String>,
    /// The template a new note made in the folder starts from. The reference
    /// is soft: a template archived later is skipped where it is used.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub(crate) template_id: Option<String>,
    /// Only on All notes.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub(crate) builtin: Option<FolderBuiltin>,
}

/// A layout: how a Notes section's view shows notes, by its kind. A card
/// design is the browser's own JSON, stored as given once it is an object of
/// at most 16 KB.
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub(crate) enum ViewSettings {
    List {
        /// How many notes the list shows on a dashboard, such as the five
        /// most recently changed; 20 when absent.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[cfg_attr(test, ts(optional))]
        count: Option<u8>,
    },
    Cards {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[cfg_attr(test, ts(optional))]
        cards: Option<OpaqueJson>,
    },
    Table {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[cfg_attr(test, ts(optional))]
        table: Option<ViewTablePresentation>,
    },
    Board {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[cfg_attr(test, ts(optional))]
        board: Option<ViewBoardPresentation>,
        /// The design of the cards in its lanes.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[cfg_attr(test, ts(optional))]
        cards: Option<OpaqueJson>,
    },
    Calendar {
        /// The date property notes are placed by, such as `meta.due_date`.
        field: String,
    },
    /// How many notes match, as one figure.
    Count {},
    /// Notes as dots in wedges by a facet, or the facets themselves.
    Map {
        #[serde(rename = "groupBy")]
        group_by: MapGroupBy,
        edges: MapEdges,
        mode: MapMode,
    },
}

impl ViewSettings {
    #[cfg(test)]
    pub(crate) const fn kind(&self) -> ViewKind {
        match self {
            Self::List { .. } => ViewKind::List,
            Self::Cards { .. } => ViewKind::Cards,
            Self::Table { .. } => ViewKind::Table,
            Self::Board { .. } => ViewKind::Board,
            Self::Calendar { .. } => ViewKind::Calendar,
            Self::Count {} => ViewKind::Count,
            Self::Map { .. } => ViewKind::Map,
        }
    }

    pub(crate) fn validate(&self) -> Result<(), String> {
        match self {
            Self::Cards { cards } | Self::Board { cards, .. } => {
                if let Some(cards) = cards
                    && (!cards.0.is_object() || cards.0.to_string().len() > MAX_CARD_DESIGN_BYTES)
                {
                    return Err(format!(
                        "A layout needs a card design object of at most {MAX_CARD_DESIGN_BYTES} bytes."
                    ));
                }
            }
            Self::Calendar { field } => validate_field(field)?,
            Self::Map { group_by, .. } => group_by.validate()?,
            Self::Table { table } => {
                if let Some(group) = table.as_ref().and_then(|table| table.group_by.as_deref())
                    && (group.is_empty()
                        || group.len() > FIELD_LENGTH
                        || group.contains(char::is_control))
                {
                    return Err("Choose a property to group the table by.".to_owned());
                }
            }
            Self::List { count } => {
                if count.is_some_and(|count| !(1..=50).contains(&count)) {
                    return Err("Show 1 to 50 notes in a list.".to_owned());
                }
            }
            Self::Count {} => {}
        }
        Ok(())
    }
}

/// The query a folder's notes match: its rules within the active pages.
pub(crate) fn notes_query(rules: &QueryDocument) -> Result<QueryDocument, String> {
    QueryDocument::active_pages()
        .compose(rules)
        .map_err(|errors| errors[0].message.clone())
}

pub(crate) fn validate_title(meta: &Map<String, Value>, noun: &str) -> Result<(), String> {
    let title = meta.get("title").and_then(Value::as_str).unwrap_or("");
    if title.trim() != title
        || title.is_empty()
        || title.chars().count() > TITLE_LENGTH
        || title.contains(char::is_control)
    {
        return Err(format!(
            "Give the {noun} a title of 1 to {TITLE_LENGTH} characters on one line."
        ));
    }
    Ok(())
}

fn validate_field(field: &str) -> Result<(), String> {
    if field.is_empty() || field.len() > FIELD_LENGTH || field.contains(char::is_control) {
        return Err("Choose a date field.".to_owned());
    }
    Ok(())
}

fn validate_query(query: &QueryDocument) -> Result<(), String> {
    if query.version != 1 {
        return Err("Choose query document version 1.".into());
    }
    Ok(())
}

pub(crate) fn read_folder(content: &Value) -> Result<SmartFolderContent, String> {
    serde::Deserialize::deserialize(content)
        .map_err(|error| format!("Invalid smart folder content: {error}"))
}

/// One smart folder record, on its own.
pub(crate) fn validate_folder(item: &Value) -> Result<SmartFolderContent, String> {
    let meta = item["meta"]
        .as_object()
        .ok_or("Item metadata must be an object.")?;
    validate_title(meta, "smart folder")?;
    let folder = read_folder(&item["content"])?;
    validate_query(&folder.query)?;
    if !super::position::is_valid(&folder.position) {
        return Err("A smart folder needs a valid place.".into());
    }
    if let Some(id) = &folder.default_dashboard_id
        && !super::identity::is_item_id(id)
    {
        return Err("A smart folder's default dashboard must be an item ID.".into());
    }
    if let Some(field) = &folder.calendar_field {
        validate_field(field)?;
    }
    if let Some(id) = &folder.template_id
        && !super::identity::is_item_id(id)
    {
        return Err("A smart folder's template must be an item ID.".into());
    }
    if folder.builtin == Some(FolderBuiltin::AllNotes) {
        if meta.get("state").and_then(Value::as_str) != Some("active") {
            return Err("All notes cannot be archived.".into());
        }
        if !folder.query.is_empty() {
            return Err("All notes has no rules.".into());
        }
    }
    Ok(folder)
}

/// A folder's default dashboard: the one it names while that is among
/// `dashboards`, its active dashboards by place; otherwise the first of
/// them, or none when it has none.
pub(crate) fn resolve_default<'a>(stored: Option<&str>, dashboards: &[&'a str]) -> Option<&'a str> {
    stored
        .and_then(|id| dashboards.iter().find(|dashboard| **dashboard == id))
        .or_else(|| dashboards.first())
        .copied()
}

/// A change to an optional field: left as it is, cleared, or set.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) enum FieldChange<T> {
    #[default]
    Keep,
    Clear,
    Set(T),
}

impl<T> FieldChange<T> {
    /// Serde's reading of an optional request field: absent keeps, `null`
    /// clears and a value sets.
    pub(crate) fn deserialize<'de, D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: serde::Deserializer<'de>,
        T: Deserialize<'de>,
    {
        Option::<T>::deserialize(deserializer).map(|value| value.map_or(Self::Clear, Self::Set))
    }

    /// Apply the change to `key` of a JSON object.
    pub(crate) fn apply(self, fields: &mut Value, key: &str)
    where
        T: Serialize,
    {
        match self {
            Self::Keep => {}
            Self::Clear => {
                fields.as_object_mut().map(|fields| fields.remove(key));
            }
            Self::Set(value) => fields[key] = json!(value),
        }
    }
}

/// Where a record goes among its siblings.
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub(crate) enum Placement {
    First,
    Last,
    /// Right after this sibling.
    After {
        id: String,
    },
}

/// A key for `placement` among `siblings`, given as (ID, key) in order,
/// leaving out the record being placed.
pub(crate) fn place(
    placement: &Placement,
    siblings: &[(String, String)],
) -> Result<String, String> {
    let keys: Vec<&str> = siblings.iter().map(|(_, key)| key.as_str()).collect();
    match placement {
        Placement::First => super::position::between(None, keys.first().copied()),
        Placement::Last => super::position::between(keys.last().copied(), None),
        Placement::After { id } => {
            let index = siblings
                .iter()
                .position(|(sibling, _)| sibling == id)
                .ok_or("Choose a sibling to place it after.")?;
            super::position::between(Some(keys[index]), keys.get(index + 1).copied())
        }
    }
}

/// A smart folder as a starter or a setup describes it: `{ "title",
/// "query", "calendarField", "template", … }`, its template named by its key
/// in the setup. Its default is the dashboard made with it.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct FolderSpec {
    title: String,
    #[serde(default)]
    summary: Option<String>,
    #[serde(default)]
    icon: Option<Value>,
    #[serde(default)]
    color: Option<String>,
    #[serde(default)]
    cover: Option<Value>,
    query: QueryDocument,
    #[serde(default)]
    calendar_field: Option<String>,
    /// A setup's template, by its key in the setup.
    #[serde(default)]
    template: Option<String>,
}

/// What a new project starts with, as the packaged starter describes it:
/// `{ "folder": { "title", "query", … }, "dashboards": [ … ] }`, All notes
/// and the dashboards inside it, the first of them its default and the start
/// page. A dashboard's `key` names it to a Links widget of another.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct StarterSpec {
    folder: FolderSpec,
    #[serde(default)]
    dashboards: Vec<super::dashboards::DashboardSpec>,
}

/// Names the setup's own records use for each other.
#[derive(Default)]
pub(crate) struct SpecKeys<'a> {
    pub(crate) templates: Option<&'a HashMap<String, String>>,
    pub(crate) pages: Option<&'a HashMap<String, String>>,
    /// The starter's dashboards, by their keys.
    pub(crate) dashboards: Option<&'a HashMap<String, String>>,
}

impl SpecKeys<'_> {
    pub(crate) fn template(&self, key: &str) -> Result<String, String> {
        self.templates
            .and_then(|ids| ids.get(key))
            .cloned()
            .ok_or_else(|| format!("The setup uses template {key}, which it does not include."))
    }
    pub(crate) fn page(&self, key: &str) -> Result<String, String> {
        self.pages
            .and_then(|ids| ids.get(key))
            .cloned()
            .ok_or_else(|| format!("The setup uses page {key}, which it does not include."))
    }
    pub(crate) fn dashboard(&self, key: &str) -> Result<String, String> {
        self.dashboards
            .and_then(|ids| ids.get(key))
            .cloned()
            .ok_or_else(|| format!("A link opens dashboard {key}, which is not included."))
    }
}

/// What a new folder is besides its spec: its identity, given before the
/// dashboards inside it are made, its title and place, and its default.
pub(crate) struct NewFolderPlace<'a> {
    pub(crate) id: &'a str,
    pub(crate) title: &'a str,
    pub(crate) position: &'a str,
    pub(crate) builtin: Option<FolderBuiltin>,
    pub(crate) default_dashboard: Option<&'a str>,
}

impl FolderSpec {
    /// The new folder `place` describes. A setup's folder names its template
    /// by its key in the setup.
    pub(crate) fn instantiate(
        &self,
        place: &NewFolderPlace<'_>,
        keys: &SpecKeys<'_>,
        timezone: &str,
        values: &mut AuthoringValues<'_>,
    ) -> Result<Value, String> {
        let NewFolderPlace {
            id: folder_id,
            title,
            position,
            builtin,
            default_dashboard,
        } = *place;
        let mut content = json!({"query": self.query, "position": position});
        if let Some(id) = default_dashboard {
            content["defaultDashboardId"] = json!(id);
        }
        if let Some(field) = &self.calendar_field {
            content["calendarField"] = json!(field);
        }
        if let Some(key) = &self.template {
            content["templateId"] = json!(keys.template(key)?);
        }
        if let Some(builtin) = builtin {
            content["builtin"] = json!(builtin);
        }
        let mut meta = json!({"type": "smart_folder", "state": "active", "title": title.trim()});
        for (key, value) in [
            ("summary", self.summary.clone().map(Value::String)),
            ("icon", self.icon.clone()),
            ("color", self.color.clone().map(Value::String)),
            ("cover", self.cover.clone()),
        ] {
            if let Some(value) = value {
                meta[key] = value;
            }
        }
        let folder = super::assemble::assemble_item(
            &json!({"id": folder_id, "meta": meta, "content": content}),
            None,
            timezone,
            values,
        )?;
        super::item::validate_item(&folder, folder_id)?;
        Ok(folder)
    }
}

impl StarterSpec {
    pub(crate) fn parse(value: &Value) -> Result<Self, String> {
        serde_json::from_value(value.clone()).map_err(|error| error.to_string())
    }

    /// All notes at `position` and the dashboards inside it, in order, with
    /// fresh identities; the first dashboard is its default.
    pub(crate) fn instantiate(
        &self,
        position: &str,
        timezone: &str,
        values: &mut AuthoringValues<'_>,
    ) -> Result<(Value, Vec<Value>), String> {
        let id = values.next_id()?;
        let dashboards =
            super::dashboards::instantiate_all(&self.dashboards, &id, timezone, values)?;
        let folder = self.folder.instantiate(
            &NewFolderPlace {
                id: &id,
                title: &self.folder.title,
                position,
                builtin: Some(FolderBuiltin::AllNotes),
                default_dashboard: dashboards
                    .first()
                    .and_then(|dashboard| dashboard["id"].as_str()),
            },
            &SpecKeys::default(),
            timezone,
            values,
        )?;
        Ok((folder, dashboards))
    }
}

/// The packaged starter's All notes, then the dashboards inside it, with
/// fresh identities, and the start page: its first dashboard.
#[cfg(test)]
pub(crate) fn starter_items(timezone: &str) -> (String, Vec<Value>) {
    let spec = StarterSpec::parse(
        &serde_json::from_str(include_str!("../../../resources/workspace-starter.json"))
            .unwrap_or_default(),
    )
    .unwrap_or_else(|error| panic!("{error}"));
    let (folder, dashboards) = crate::store::commands::with_authoring_values(|values| {
        spec.instantiate("i", timezone, values)
    })
    .unwrap_or_else(|error| panic!("{error}"));
    (
        dashboards[0]["id"].as_str().unwrap_or_default().to_owned(),
        std::iter::once(folder).chain(dashboards).collect(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    const FOLDER: &str = "01a0e2a0-0000-7000-8000-0000000000f1";
    const DASHBOARD: &str = "01a0e2a0-0000-7000-8000-0000000000d1";

    fn item(kind: &str, title: &str, content: &Value) -> Value {
        json!({"id": FOLDER, "meta": {"type": kind, "state": "active", "title": title}, "content": content})
    }

    /// A tab's layout, read and checked.
    fn layout(layout: &Value) -> Result<ViewSettings, String> {
        let settings: ViewSettings =
            serde_json::from_value(layout.clone()).map_err(|error| error.to_string())?;
        settings.validate()?;
        Ok(settings)
    }

    #[test]
    fn folders_have_a_title_rules_a_place_and_perhaps_a_default() {
        let empty = json!({"version": 1, "clauses": [], "sort": []});
        validate_folder(&item(
            "smart_folder",
            "Drafts",
            &json!({"query": empty, "position": "i"}),
        ))
        .unwrap();
        let folder = validate_folder(&item(
            "smart_folder",
            "Drafts",
            &json!({"query": empty, "position": "i", "defaultDashboardId": DASHBOARD}),
        ))
        .unwrap();
        assert_eq!(folder.default_dashboard_id.as_deref(), Some(DASHBOARD));
        for (title, content) in [
            ("", json!({"query": empty, "position": "i"})),
            (" Drafts", json!({"query": empty, "position": "i"})),
            (
                &"x".repeat(TITLE_LENGTH + 1),
                json!({"query": empty, "position": "i"}),
            ),
            ("Drafts", json!({"query": "#draft", "position": "i"})),
            ("Drafts", json!({"query": empty, "position": "i0"})),
            ("Drafts", json!({"query": empty})),
            // A folder shows its notes through its dashboards, not a layout.
            (
                "Drafts",
                json!({"query": empty, "position": "i", "layout": {"kind": "list"}}),
            ),
            (
                "Drafts",
                json!({"query": empty, "position": "i", "defaultDashboardId": "today"}),
            ),
            (
                "Drafts",
                json!({"query": empty, "position": "i", "templateId": "x"}),
            ),
            (
                "Drafts",
                json!({"query": empty, "position": "i", "calendarField": ""}),
            ),
            (
                "Drafts",
                json!({"query": empty, "position": "i", "widgets": []}),
            ),
            (
                "Drafts",
                json!({"query": empty, "position": "i", "views": []}),
            ),
            (
                "Drafts",
                json!({"query": empty, "position": "i", "builtin": "trash"}),
            ),
        ] {
            assert!(
                validate_folder(&item("smart_folder", title, &content)).is_err(),
                "{title} {content}"
            );
        }
    }

    #[test]
    fn a_folders_default_is_its_named_dashboard_while_inside_it_else_its_first() {
        let dashboards = ["a", "b", "c"];
        assert_eq!(resolve_default(Some("b"), &dashboards), Some("b"));
        // Archived or moved away: the first by place.
        assert_eq!(resolve_default(Some("gone"), &dashboards), Some("a"));
        assert_eq!(resolve_default(None, &dashboards), Some("a"));
        assert_eq!(resolve_default(Some("b"), &[]), None);
        assert_eq!(resolve_default(None, &[]), None);
    }

    #[test]
    fn all_notes_has_no_rules_and_stays_active() {
        let empty = json!({"version": 1, "clauses": [], "sort": []});
        let mut all = item(
            "smart_folder",
            "All notes",
            &json!({"query": empty, "position": "i", "builtin": "all_notes"}),
        );
        validate_folder(&all).unwrap();
        all["meta"]["state"] = json!("archived");
        assert!(validate_folder(&all).unwrap_err().contains("archived"));
        all["meta"]["state"] = json!("active");
        all["content"]["query"]["clauses"] =
            json!([{"polarity":"required","predicate":{"kind":"has","field":"status"}}]);
        assert!(validate_folder(&all).is_err());
    }

    #[test]
    fn a_table_groups_by_a_property_it_names() {
        layout(&json!({"kind": "table", "table": {"groupBy": "meta.stage"}})).unwrap();
        for group in ["", "two\nlines"] {
            assert!(layout(&json!({"kind": "table", "table": {"groupBy": group}})).is_err());
        }
    }

    #[test]
    fn layouts_hold_only_their_kinds_settings() {
        layout(&json!({"kind": "list"})).unwrap();
        layout(&json!({"kind": "list", "count": 5})).unwrap();
        layout(&json!({"kind": "count"})).unwrap();
        for count in [0, 51] {
            assert!(layout(&json!({"kind": "list", "count": count})).is_err());
        }
        // Tasks are a section of their own, not a way to show notes.
        assert!(layout(&json!({"kind": "tasks"})).is_err());
        layout(
            &json!({"kind": "board", "board": {"groupBy": "meta.status"}, "cards": {"version": 1}}),
        )
        .unwrap();
        layout(&json!({"kind": "table", "table": {"columns": [{"field": "title"}]}})).unwrap();
        layout(&json!({"kind": "calendar", "field": "meta.due_date"})).unwrap();
        let map = layout(
            &json!({"kind": "map", "groupBy": {"kind": "tag"}, "edges": "links", "mode": "notes"}),
        )
        .unwrap();
        assert_eq!(map.kind(), ViewKind::Map);
        let design = json!({"version": 1, "future": {"region": "anything"}});
        let cards = layout(&json!({"kind": "cards", "cards": design})).unwrap();
        assert_eq!(serde_json::to_value(&cards).unwrap()["cards"], design);
        for content in [
            json!({"kind": "kanban"}),
            json!({"kind": "list", "cards": {}}),
            json!({"kind": "cards", "table": {}}),
            json!({"kind": "cards", "cards": ["fields"]}),
            json!({"kind": "cards", "cards": {"note": "x".repeat(MAX_CARD_DESIGN_BYTES)}}),
            json!({"kind": "calendar"}),
            json!({"kind": "map"}),
            json!({"kind": "map", "groupBy": {"kind": "property"}, "edges": "links", "mode": "notes"}),
            json!({"kind": "map", "groupBy": {"kind": "tag"}, "edges": "links", "mode": "notes", "cards": {}}),
            json!({"kind": "dashboard", "widgets": []}),
            json!({"kind": "list", "widgets": []}),
            json!({"kind": "list", "mode": "cards"}),
            json!("list"),
        ] {
            assert!(layout(&content).is_err(), "{content}");
        }
    }

    #[test]
    fn placement_finds_a_key_among_siblings() {
        let siblings = vec![
            ("a".to_owned(), "i".to_owned()),
            ("b".to_owned(), "r".to_owned()),
        ];
        assert_eq!(place(&Placement::First, &siblings).unwrap(), "9");
        assert_eq!(place(&Placement::Last, &siblings).unwrap(), "w");
        assert_eq!(
            place(&Placement::After { id: "a".into() }, &siblings).unwrap(),
            "n"
        );
        assert_eq!(
            place(&Placement::After { id: "b".into() }, &siblings).unwrap(),
            "w"
        );
        assert!(place(&Placement::After { id: "c".into() }, &siblings).is_err());
        assert_eq!(place(&Placement::Last, &[]).unwrap(), "i");
    }

    #[test]
    fn the_starter_makes_all_notes_opening_on_today_beside_writing() {
        let spec = StarterSpec::parse(
            &serde_json::from_str(include_str!("../../../resources/workspace-starter.json"))
                .unwrap(),
        )
        .unwrap();
        let instantiate = || {
            crate::store::commands::with_authoring_values(|values| {
                spec.instantiate("i", "UTC", values)
            })
            .unwrap()
        };
        let (folder, dashboards) = instantiate();
        assert_eq!(folder["meta"]["title"], "All notes");
        assert_eq!(folder["content"]["builtin"], "all_notes");
        assert!(folder["content"].get("layout").is_none());
        let titles: Vec<&Value> = dashboards
            .iter()
            .map(|dashboard| &dashboard["meta"]["title"])
            .collect();
        assert_eq!(titles, [&json!("Today"), &json!("Writing")]);
        let (today, writing) = (&dashboards[0], &dashboards[1]);
        // All notes opens on Today.
        assert_eq!(folder["content"]["defaultDashboardId"], today["id"]);
        let kinds = |dashboard: &Value| -> Vec<String> {
            dashboard["content"]["widgets"]
                .as_array()
                .unwrap()
                .iter()
                .map(|widget| widget["config"]["kind"].as_str().unwrap().to_owned())
                .collect()
        };
        assert_eq!(
            kinds(today),
            ["introduction", "continue_writing", "tasks", "links"]
        );
        assert_eq!(
            kinds(writing),
            [
                "writing_goal",
                "writing_rhythm",
                "writing_activity",
                "writing_stats"
            ]
        );
        // Today's ways in open Writing.
        let links = &today["content"]["widgets"][3]["config"]["links"];
        assert_eq!(links[0]["target"]["id"], writing["id"]);
        for dashboard in &dashboards {
            assert_eq!(dashboard["meta"]["type"], "dashboard");
            assert_eq!(dashboard["content"]["folderId"], folder["id"]);
            // They draw on All notes, their folder, so their widgets name none.
            assert!(
                dashboard["content"]["widgets"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .all(|widget| widget.get("folderId").is_none())
            );
            super::super::item::validate_item(dashboard, dashboard["id"].as_str().unwrap())
                .unwrap();
        }
        // Fresh identities each time.
        let (again, again_dashboards) = instantiate();
        assert_ne!(again["id"], folder["id"]);
        assert_ne!(
            again_dashboards[0]["content"]["widgets"][0]["id"],
            today["content"]["widgets"][0]["id"]
        );
    }

    #[test]
    fn folder_specs_take_no_layout_and_no_views() {
        let run = |spec: Value| {
            let spec: FolderSpec =
                serde_json::from_value(spec).map_err(|error| error.to_string())?;
            crate::store::commands::with_authoring_values(|values| {
                spec.instantiate(
                    &NewFolderPlace {
                        id: FOLDER,
                        title: "Drafts",
                        position: "i",
                        builtin: None,
                        default_dashboard: Some(DASHBOARD),
                    },
                    &SpecKeys::default(),
                    "UTC",
                    values,
                )
            })
        };
        let empty = json!({"version": 1, "clauses": [], "sort": []});
        let folder = run(json!({"title": "Drafts", "query": empty})).unwrap();
        assert_eq!(folder["id"], FOLDER);
        assert_eq!(folder["content"]["defaultDashboardId"], DASHBOARD);
        assert!(folder["content"].get("layout").is_none());
        for spec in [
            json!({"title": "Drafts", "query": empty, "views": [{"title": "List", "kind": "list"}]}),
            json!({"title": "Drafts", "query": empty, "layout": {"kind": "list"}}),
            json!({"title": "Drafts", "query": empty, "calendarField": ""}),
        ] {
            assert!(run(spec.clone()).is_err(), "{spec}");
        }
    }
}
