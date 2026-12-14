// SPDX-License-Identifier: MPL-2.0
// Copyright (c) 2023–2026 BluInk

//! Dashboards: pages of widgets (sections, in the browser), each inside one
//! smart folder, in their order among that folder's dashboards. A widget that
//! counts or shows notes draws on the folder it names, or the dashboard's when
//! it names none; a Notes section holds its own tabs. Rules between records
//! (the dashboard's folder is active, a widget's folder is active when
//! written, archiving a folder archives its dashboards) are kept by the
//! store's writer.
use super::assemble::AuthoringValues;
use super::folders::SpecKeys;
use super::widgets::{self, DashboardWidget};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};

/// A dashboard's content. Its title, icon, colour, cover and summary are the
/// item's metadata.
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct DashboardContent {
    /// The smart folder the dashboard is inside.
    pub(crate) folder_id: String,
    /// Its place among its folder's dashboards (see `position`).
    pub(crate) position: String,
    /// One line saying what the dashboard is for.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) description: Option<String>,
    /// Its sections, in order.
    pub(crate) widgets: Vec<DashboardWidget>,
}

/// The dashboard's content, refusing fields it and its tabs do not have.
pub(crate) fn read_dashboard(content: &Value) -> Result<DashboardContent, String> {
    let dashboard: DashboardContent = serde::Deserialize::deserialize(content)
        .map_err(|error| format!("Invalid dashboard content: {error}"))?;
    widgets::read_widgets(&content["widgets"])?;
    Ok(dashboard)
}

/// A line under a dashboard's title or a widget's heading: one trimmed line
/// of 1 to 280 characters.
pub(crate) fn validate_description(description: &str) -> Result<(), String> {
    if widgets::one_line(
        &Value::from(description),
        widgets::DESCRIPTION_LENGTH as usize,
    ) {
        Ok(())
    } else {
        Err(format!(
            "Describe the dashboard in one line of 1 to {} characters, or not at all.",
            widgets::DESCRIPTION_LENGTH
        ))
    }
}

/// One dashboard record, on its own. Its folder, and the folders and targets
/// its widgets name, are checked by the store when they are written.
pub(crate) fn validate_dashboard(item: &Value) -> Result<DashboardContent, String> {
    let meta = item["meta"]
        .as_object()
        .ok_or("Item metadata must be an object.")?;
    super::folders::validate_title(meta, "dashboard")?;
    let dashboard = read_dashboard(&item["content"])?;
    if !super::identity::is_item_id(&dashboard.folder_id) {
        return Err("A dashboard must name the smart folder it is inside.".into());
    }
    if !super::position::is_valid(&dashboard.position) {
        return Err("A dashboard needs a valid place.".into());
    }
    if let Some(description) = &dashboard.description {
        validate_description(description)?;
    }
    widgets::validate_all(&dashboard.widgets)?;
    Ok(dashboard)
}

/// A dashboard as a starter or a setup describes it: `{ "key", "title",
/// "icon", "color", "cover", "description", "widgets": [ { "title",
/// "config", … } ] }`, its widgets without IDs, naming the setup's templates
/// and pages, and the starter's dashboards a link opens, by their keys.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct DashboardSpec {
    /// The name a starter's Links widget opens it by.
    #[serde(default)]
    key: Option<String>,
    #[serde(default)]
    title: Option<String>,
    #[serde(default)]
    icon: Option<Value>,
    #[serde(default)]
    color: Option<String>,
    #[serde(default)]
    cover: Option<Value>,
    #[serde(default)]
    description: Option<String>,
    widgets: Vec<Value>,
}

/// What a new dashboard is besides its spec: its identity, the folder it is
/// inside, its place there, and the title it takes unless the spec gives one.
pub(crate) struct NewDashboardPlace<'a> {
    pub(crate) id: &'a str,
    pub(crate) title: &'a str,
    pub(crate) position: &'a str,
    pub(crate) folder: &'a str,
    /// All notes, for a setup whose sections may draw on every note with
    /// `"allNotes": true`, as GTD's task lists do from inside its folder.
    pub(crate) all_notes: Option<&'a str>,
}

impl DashboardSpec {
    /// A new dashboard parsed from a spec's JSON.
    pub(crate) fn parse(value: Value) -> Result<Self, String> {
        serde_json::from_value(value).map_err(|error| error.to_string())
    }

    /// The new dashboard `place` describes, titled as the spec says or as
    /// the place does, its widgets and tabs with fresh identities. Widgets
    /// that count or show notes draw on its folder unless they name another
    /// or, in a setup, say `"allNotes": true`.
    pub(crate) fn instantiate(
        &self,
        place: &NewDashboardPlace<'_>,
        keys: &SpecKeys<'_>,
        timezone: &str,
        values: &mut AuthoringValues<'_>,
    ) -> Result<Value, String> {
        let NewDashboardPlace {
            id,
            title,
            position,
            folder,
            all_notes,
        } = *place;
        let mut widgets = Vec::new();
        for widget in &self.widgets {
            let mut widget = widget
                .as_object()
                .cloned()
                .ok_or("Each widget must be an object.")?;
            if let Some(mark) = widget.remove("allNotes") {
                if mark != Value::Bool(true) || widget.contains_key("folderId") {
                    return Err(
                        "A section draws on all notes with \"allNotes\": true, and names no folder."
                            .into(),
                    );
                }
                let all_notes = all_notes.ok_or("Only a setup's sections draw on all notes.")?;
                // Inside All notes already, it draws on the dashboard's folder.
                if all_notes != folder {
                    widget.insert("folderId".into(), json!(all_notes));
                }
            }
            resolve_widget(&mut widget, keys, values)?;
            widgets.push(Value::Object(widget));
        }
        let mut content = json!({"folderId": folder, "position": position, "widgets": widgets});
        if let Some(description) = &self.description {
            content["description"] = json!(description);
        }
        let title = self.title.as_deref().unwrap_or(title).trim();
        let mut meta = json!({"type": "dashboard", "state": "active", "title": title});
        for (key, value) in [
            ("icon", self.icon.clone()),
            ("color", self.color.clone().map(Value::String)),
            ("cover", self.cover.clone()),
        ] {
            if let Some(value) = value {
                meta[key] = value;
            }
        }
        let item = super::assemble::assemble_item(
            &json!({"id": id, "meta": meta, "content": content}),
            None,
            timezone,
            values,
        )?;
        super::item::validate_item(&item, id)?;
        Ok(item)
    }
}

/// The starter's dashboards, each titled, in order inside `folder`. Their
/// identities are chosen first, so a Links widget can open any of them by
/// its key.
pub(crate) fn instantiate_all(
    specs: &[DashboardSpec],
    folder: &str,
    timezone: &str,
    values: &mut AuthoringValues<'_>,
) -> Result<Vec<Value>, String> {
    let ids = specs
        .iter()
        .map(|_| values.next_id())
        .collect::<Result<Vec<_>, _>>()?;
    let mut by_key = std::collections::HashMap::new();
    for (spec, id) in specs.iter().zip(&ids) {
        if let Some(key) = &spec.key
            && by_key.insert(key.clone(), id.clone()).is_some()
        {
            return Err(format!("The starter has two dashboards named {key}."));
        }
    }
    let keys = SpecKeys {
        dashboards: Some(&by_key),
        ..SpecKeys::default()
    };
    let mut previous: Option<String> = None;
    let mut dashboards = Vec::new();
    for (spec, id) in specs.iter().zip(&ids) {
        let title = spec
            .title
            .clone()
            .ok_or("Each dashboard of the starter needs a title.")?;
        let position = super::position::between(previous.as_deref(), None)?;
        dashboards.push(spec.instantiate(
            &NewDashboardPlace {
                id,
                title: &title,
                position: &position,
                folder,
                all_notes: None,
            },
            &keys,
            timezone,
            values,
        )?);
        previous = Some(position);
    }
    Ok(dashboards)
}

/// A new folder's Overview: a dashboard inside it at `position`, holding one
/// Notes section that lists the folder's notes.
pub(crate) fn overview(
    folder: &str,
    position: &str,
    timezone: &str,
    values: &mut AuthoringValues<'_>,
) -> Result<Value, String> {
    let spec = DashboardSpec::parse(json!({
        "title": "Overview",
        "widgets": [{"config": {"kind": "view", "tabs": [{"title": "List", "kind": "list"}]}}]
    }))?;
    let id = values.next_id()?;
    spec.instantiate(
        &NewDashboardPlace {
            id: &id,
            title: "Overview",
            position,
            folder,
            all_notes: None,
        },
        &SpecKeys::default(),
        timezone,
        values,
    )
}

/// A spec's widget, given an identity and its tabs theirs, with the
/// templates and pages it names by key resolved.
fn resolve_widget(
    widget: &mut Map<String, Value>,
    keys: &SpecKeys<'_>,
    values: &mut AuthoringValues<'_>,
) -> Result<(), String> {
    if widget.contains_key("id") {
        return Err("Widgets in a starter or setup take no ID.".into());
    }
    widget.insert("id".into(), json!(values.next_id()?));
    let kind = widget["config"]["kind"]
        .as_str()
        .ok_or("Each widget needs its settings.")?
        .to_owned();

    let config = widget
        .get_mut("config")
        .and_then(Value::as_object_mut)
        .ok_or("Each widget needs its settings.")?;
    // A Notes or Tasks section's tabs each take an identity.
    if matches!(kind.as_str(), "view" | "tasks") {
        for tab in config
            .get_mut("tabs")
            .and_then(Value::as_array_mut)
            .ok_or("A Notes or Tasks section needs its tabs.")?
        {
            let tab = tab.as_object_mut().ok_or("Each tab must be an object.")?;
            if tab.contains_key("id") {
                return Err("Tabs in a starter or setup take no ID.".into());
            }
            tab.insert("id".into(), json!(values.next_id()?));
        }
    }
    match kind.as_str() {
        "create_buttons" => {
            let ids = config
                .get("templateIds")
                .and_then(Value::as_array)
                .ok_or("Create buttons need a list of templates.")?
                .iter()
                .map(|key| keys.template(key.as_str().unwrap_or_default()))
                .collect::<Result<Vec<_>, _>>()?;
            config.insert("templateIds".into(), json!(ids));
        }
        // A task list names its page, such as an inbox, by its key.
        "tasks" => {
            if let Some(key) = config.get("noteId").and_then(Value::as_str) {
                let id = keys.page(key)?;
                config.insert("noteId".into(), json!(id));
            }
        }
        // A starter's links open its other dashboards, by their keys.
        "links" => {
            for link in config
                .get_mut("links")
                .and_then(Value::as_array_mut)
                .ok_or("Links need a list of links.")?
            {
                let target = link
                    .get_mut("target")
                    .and_then(Value::as_object_mut)
                    .ok_or("Each link needs a target.")?;
                if target.get("kind").and_then(Value::as_str) != Some("dashboard") {
                    return Err("Links in a starter or setup open only its dashboards.".into());
                }
                let key = target.get("id").and_then(Value::as_str).unwrap_or_default();
                let id = keys.dashboard(key)?;
                target.insert("id".into(), json!(id));
            }
        }
        _ => {}
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    const ID: &str = "01a0e2a0-0000-7000-8000-0000000000d1";
    const FOLDER: &str = "01a0e2a0-0000-7000-8000-0000000000f1";

    fn dashboard(title: &str, content: &Value) -> Value {
        json!({"id": ID, "meta": {"type": "dashboard", "state": "active", "title": title}, "content": content})
    }

    #[test]
    fn dashboards_have_a_folder_a_title_a_place_a_line_and_widgets() {
        validate_dashboard(&dashboard(
            "Weekly review",
            &json!({"folderId": FOLDER, "position": "i", "description": "What to look at on Fridays.", "widgets": [
                {"id": ID, "folderId": FOLDER, "title": "Projects", "description": "Those still moving.", "config": {"kind": "view", "tabs": [
                    {"id": ID, "title": "Active", "kind": "table", "query": {"version": 1, "clauses": [], "sort": []}}
                ]}},
                {"id": FOLDER, "config": {"kind": "writing_goal"}}
            ]}),
        ))
        .unwrap();
        for (title, content) in [
            ("", json!({"position": "i", "widgets": []})),
            (" Home", json!({"position": "i", "widgets": []})),
            ("Home", json!({"position": "i0", "widgets": []})),
            ("Home", json!({"widgets": []})),
            ("Home", json!({"position": "i"})),
            (
                "Home",
                json!({"position": "i", "widgets": [], "description": ""}),
            ),
            (
                "Home",
                json!({"position": "i", "widgets": [], "description": "Two\nlines"}),
            ),
            (
                "Home",
                json!({"position": "i", "widgets": [], "description": "x".repeat(281)}),
            ),
            (
                "Home",
                json!({"position": "i", "widgets": [], "folderIds": [FOLDER]}),
            ),
            (
                "Home",
                json!({"position": "i", "widgets": [], "kind": "dashboard"}),
            ),
            (
                "Home",
                json!({"position": "i", "widgets": [
                    {"id": ID, "config": {"kind": "writing_goal"}},
                    {"id": ID, "config": {"kind": "writing_goal"}}
                ]}),
            ),
            (
                "Home",
                json!({"position": "i", "widgets": [{"id": ID, "config": {"kind": "view", "viewId": FOLDER}}]}),
            ),
            (
                "Home",
                json!({"position": "i", "widgets": [{"id": ID, "config": {"kind": "view", "tabs": [
                    {"id": ID, "title": "All", "kind": "list", "widgets": []}
                ]}}]}),
            ),
            (
                "Home",
                json!({"position": "i", "widgets": [{"id": ID, "height": "tall", "config": {"kind": "writing_goal"}}]}),
            ),
        ] {
            let mut content = content;
            if content.get("folderId").is_none() {
                content["folderId"] = json!(FOLDER);
            }
            assert!(
                validate_dashboard(&dashboard(title, &content)).is_err(),
                "{title} {content}"
            );
        }
        // A dashboard is inside a folder, named by its ID.
        for folder in [json!(null), json!("x"), json!(7)] {
            let content = json!({"folderId": folder, "position": "i", "widgets": []});
            assert!(validate_dashboard(&dashboard("Home", &content)).is_err());
        }
        assert!(
            validate_dashboard(&dashboard("Home", &json!({"position": "i", "widgets": []})))
                .is_err()
        );
    }

    #[test]
    fn specs_give_widgets_and_tabs_identities_inside_their_folder() {
        let spec: DashboardSpec = serde_json::from_value(json!({
            "description": "Capture, clarify, do.",
            "widgets": [
                {"title": "How it works", "config": {"kind": "introduction", "description": "Read me."}},
                {"title": "Projects", "config": {"kind": "view", "tabs": [
                    {"title": "Active", "kind": "table"},
                    {"title": "Stalled", "kind": "list", "query": {"version": 1, "clauses": [], "sort": []}}
                ]}},
                {"config": {"kind": "tasks", "count": 5, "tabs": [
                    {"title": "Open", "status": "open", "kind": "list"},
                    {"title": "By context", "status": "open", "kind": "board", "groupBy": "context"}
                ]}},
                {"folderId": ID, "config": {"kind": "view", "tabs": [{"title": "Count", "kind": "count"}]}}
            ]
        }))
        .unwrap();
        let item =
            crate::store::commands::with_authoring_values(|values| instantiate(&spec, values))
                .unwrap();
        assert_eq!(item["meta"]["title"], "GTD");
        assert_eq!(item["content"]["description"], "Capture, clarify, do.");
        assert_eq!(item["content"]["position"], "r");
        assert_eq!(item["content"]["folderId"], FOLDER);
        // Widgets draw on the dashboard's folder unless they name another.
        let widgets = item["content"]["widgets"].as_array().unwrap();
        assert!(widgets[0].get("folderId").is_none());
        assert!(widgets[1].get("folderId").is_none());
        assert!(widgets[2].get("folderId").is_none());
        assert_eq!(widgets[3]["folderId"], ID);
        for section in [&widgets[1], &widgets[2]] {
            let tabs = section["config"]["tabs"].as_array().unwrap();
            assert_ne!(tabs[0]["id"], tabs[1]["id"]);
            assert!(
                tabs.iter()
                    .all(|tab| super::super::identity::is_item_id(tab["id"].as_str().unwrap()))
            );
        }
        // A spec names no identities of its own.
        for widget in [
            json!({"id": ID, "config": {"kind": "writing_goal"}}),
            json!({"config": {"kind": "view", "tabs": [{"id": ID, "title": "All", "kind": "list"}]}}),
            json!({"config": {"kind": "create_buttons", "templateIds": ["missing"]}}),
        ] {
            let spec: DashboardSpec = serde_json::from_value(json!({"widgets": [widget]})).unwrap();
            assert!(
                crate::store::commands::with_authoring_values(|values| {
                    instantiate(&spec, values)
                })
                .is_err()
            );
        }
    }

    /// `spec` as a dashboard titled GTD inside `FOLDER`.
    #[test]
    fn a_setup_section_draws_on_all_notes_only_when_it_says_so() {
        const ALL: &str = "01890a5d-ac96-774b-bcce-b302099a8057";
        let spec = |widget: Value| DashboardSpec::parse(json!({"widgets": [widget]})).unwrap();
        let place = |all_notes| NewDashboardPlace {
            id: ID,
            title: "GTD",
            position: "r",
            folder: FOLDER,
            all_notes,
        };
        let tasks = json!({"kind": "tasks", "count": 5, "tabs": [{"title": "Open", "status": "open", "kind": "list"}]});
        let make = |widget: Value, all_notes| {
            crate::store::commands::with_authoring_values(|values| {
                spec(widget).instantiate(&place(all_notes), &SpecKeys::default(), "UTC", values)
            })
        };
        let item = make(json!({"allNotes": true, "config": tasks}), Some(ALL)).unwrap();
        let widget = &item["content"]["widgets"][0];
        assert_eq!(widget["folderId"], ALL);
        assert!(widget.get("allNotes").is_none());
        // Inside All notes already, it simply draws on the dashboard's folder.
        let item = make(json!({"allNotes": true, "config": tasks}), Some(FOLDER)).unwrap();
        assert!(item["content"]["widgets"][0].get("folderId").is_none());
        for widget in [
            json!({"allNotes": false, "config": tasks}),
            json!({"allNotes": "yes", "config": tasks}),
            json!({"allNotes": true, "folderId": ID, "config": tasks}),
        ] {
            assert!(make(widget, Some(ALL)).is_err());
        }
        // Only a setup knows All notes.
        assert!(make(json!({"allNotes": true, "config": tasks}), None).is_err());
    }

    fn instantiate(
        spec: &DashboardSpec,
        values: &mut AuthoringValues<'_>,
    ) -> Result<Value, String> {
        let id = values.next_id()?;
        spec.instantiate(
            &NewDashboardPlace {
                id: &id,
                title: "GTD",
                position: "r",
                folder: FOLDER,
                all_notes: None,
            },
            &SpecKeys::default(),
            "UTC",
            values,
        )
    }

    #[test]
    fn an_overview_lists_its_folders_notes() {
        let item = crate::store::commands::with_authoring_values(|values| {
            overview(FOLDER, "i", "UTC", values)
        })
        .unwrap();
        assert_eq!(item["meta"]["title"], "Overview");
        assert_eq!(item["content"]["folderId"], FOLDER);
        let widgets = item["content"]["widgets"].as_array().unwrap();
        assert_eq!(widgets.len(), 1);
        assert!(widgets[0].get("title").is_none());
        assert!(widgets[0].get("folderId").is_none());
        let tabs = widgets[0]["config"]["tabs"].as_array().unwrap();
        assert_eq!(tabs.len(), 1);
        assert_eq!(tabs[0]["title"], "List");
        assert_eq!(tabs[0]["kind"], "list");
        assert!(super::super::identity::is_item_id(
            tabs[0]["id"].as_str().unwrap()
        ));
    }

    #[test]
    fn starter_links_open_its_dashboards_by_key() {
        let specs: Vec<DashboardSpec> = serde_json::from_value(json!([
            {"title": "Today", "widgets": [{"config": {"kind": "links", "links": [{"target": {"kind": "dashboard", "id": "writing"}}]}}]},
            {"key": "writing", "title": "Writing", "widgets": []}
        ]))
        .unwrap();
        let dashboards = crate::store::commands::with_authoring_values(|values| {
            instantiate_all(&specs, FOLDER, "UTC", values)
        })
        .unwrap();
        assert_eq!(
            dashboards[0]["content"]["widgets"][0]["config"]["links"][0]["target"]["id"],
            dashboards[1]["id"]
        );
        for links in [
            json!([{"target": {"kind": "dashboard", "id": "missing"}}]),
            json!([{"target": {"kind": "folder", "id": "writing"}}]),
        ] {
            let specs: Vec<DashboardSpec> = serde_json::from_value(json!([
                {"title": "Today", "widgets": [{"config": {"kind": "links", "links": links}}]},
                {"key": "writing", "title": "Writing", "widgets": []}
            ]))
            .unwrap();
            assert!(
                crate::store::commands::with_authoring_values(|values| {
                    instantiate_all(&specs, FOLDER, "UTC", values)
                })
                .is_err(),
                "{links}"
            );
        }
    }
}
