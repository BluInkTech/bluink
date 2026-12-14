// SPDX-License-Identifier: MPL-2.0
// Copyright (c) 2023–2026 BluInk

use super::*;

const SETUPS: [(&str, &str); 6] = [
    (
        "PARA",
        include_str!("../../../resources/workspace-setups/para.json"),
    ),
    (
        "GTD",
        include_str!("../../../resources/workspace-setups/gtd.json"),
    ),
    (
        "Writing studio",
        include_str!("../../../resources/workspace-setups/writing-studio.json"),
    ),
    (
        "Research notes",
        include_str!("../../../resources/workspace-setups/research-notes.json"),
    ),
    (
        "Content calendar",
        include_str!("../../../resources/workspace-setups/content-calendar.json"),
    ),
    (
        "Journal",
        include_str!("../../../resources/workspace-setups/journal.json"),
    ),
];

fn setup(name: &str) -> Value {
    serde_json::from_str(SETUPS.iter().find(|(setup, _)| *setup == name).unwrap().1).unwrap()
}

fn templates(app: &Application) -> Vec<Value> {
    let found = execute(
        app,
        "query_items",
        json!({"query": {"version": 1, "clauses": [{"polarity": "required", "predicate": {"kind": "field", "field": "type", "operator": "match", "value": "template"}}], "sort": []}, "limit": 500}),
    )
    .unwrap();
    found["items"].as_array().unwrap().clone()
}

/// What a setup made as `title`: its folder (null without one) and its
/// dashboard.
fn create(app: &Application, source: &Value, title: &str) -> (Value, Value) {
    let created = execute(
        app,
        "create_from_setup",
        json!({"setup": source, "title": title}),
    )
    .unwrap_or_else(|error| panic!("{title}: {error}"));
    (created["folder"].clone(), created["dashboard"].clone())
}

#[test]
#[expect(
    clippy::too_many_lines,
    reason = "Each shipped setup is checked against every rule in turn."
)]
fn shipped_setups_create_their_properties_templates_folder_and_dashboard_together() {
    let project = TestProject::new("setups");
    let app = project.application();
    app.initialize_sync().unwrap();
    let all_notes = execute(&app, "list_smart_folders", json!({})).unwrap()[0]["id"].clone();
    let mut with_folders = 0;
    for (name, _) in SETUPS {
        let source = setup(name);
        let (folder, home) = create(&app, &source, &format!("My {name}"));
        if source.get("folder").is_some() {
            // A distinct set of notes: the folder holds the dashboard, its
            // default, and no Overview besides.
            with_folders += 1;
            assert_eq!(folder["title"], format!("My {name}"));
            assert_eq!(folder["query"], source["folder"]["query"]);
            assert!(folder.get("layout").is_none(), "{name}");
            assert_eq!(folder["defaultDashboardId"], home["id"], "{name}");
            let inside = execute(&app, "list_dashboards", json!({}))
                .unwrap()
                .as_array()
                .unwrap()
                .iter()
                .filter(|dashboard| dashboard["folderId"] == folder["id"])
                .count();
            assert_eq!(inside, 1, "{name}");
            assert!(folder.get("builtin").is_none());
            assert!(folder.get("views").is_none());
            assert_eq!(home["folderId"], folder["id"], "{name}");
            // The folder's template is a new template.
            let template = execute(&app, "read_item", json!({"id": folder["templateId"]})).unwrap();
            assert_eq!(template["meta"]["type"], "template", "{name}");
        } else {
            // A method over all notes: its dashboard goes inside All notes.
            assert_eq!(folder, Value::Null, "{name}");
            assert_eq!(home["folderId"], all_notes, "{name}");
        }
        assert_eq!(home["title"], format!("My {name}"), "{name}");
        assert_eq!(home["description"], source["dashboard"]["description"]);
        assert_eq!(home["state"], "active");
        let widgets = home["widgets"].as_array().unwrap();
        assert_eq!(
            widgets.len(),
            source["dashboard"]["widgets"].as_array().unwrap().len()
        );
        // Widgets draw on the dashboard's folder, naming none of their own,
        // unless the setup marks them for all notes, as GTD's task lists are.
        let marked = source["dashboard"]["widgets"].as_array().unwrap();
        for (widget, source) in widgets.iter().zip(marked) {
            let expected = if source["allNotes"] == true {
                all_notes.clone()
            } else {
                Value::Null
            };
            assert_eq!(
                widget.get("folderId").cloned().unwrap_or(Value::Null),
                expected,
                "{name}"
            );
            assert!(widget.get("allNotes").is_none(), "{name}");
        }
        // Notes sections hold their own tabs, with fresh identities.
        let sections: Vec<_> = widgets
            .iter()
            .filter(|widget| widget["config"]["kind"] == "view")
            .collect();
        assert!(!sections.is_empty(), "{name}");
        for section in sections {
            let tabs = section["config"]["tabs"].as_array().unwrap();
            assert_ne!(tabs.as_slice(), [] as [Value; 0]);
            assert!(tabs.iter().all(|tab| tab["id"].is_string()));
        }
    }
    assert_eq!(with_folders, 6);
    assert_eq!(
        execute(&app, "list_smart_folders", json!({}))
            .unwrap()
            .as_array()
            .unwrap()
            .len(),
        with_folders + 1
    );
    // The dashboards of methods go after Today inside All notes.
    let dashboards = execute(&app, "list_dashboards", json!({})).unwrap();
    let mut inside: Vec<_> = dashboards
        .as_array()
        .unwrap()
        .iter()
        .filter(|dashboard| dashboard["folderId"] == all_notes)
        .collect();
    inside.sort_by(|left, right| left["position"].as_str().cmp(&right["position"].as_str()));
    let titles: Vec<_> = inside
        .iter()
        .map(|dashboard| dashboard["title"].as_str().unwrap())
        .collect();
    // Every setup makes a folder now; none adds a dashboard to All notes.
    assert_eq!(titles, ["Today", "Writing"]);
    // A setup may name its dashboard.
    let mut named = setup("Journal");
    named["dashboard"]["title"] = json!("Daily");
    let (diary, daily) = create(&app, &named, "Diary");
    assert_eq!(diary["title"], "Diary");
    assert_eq!(daily["title"], "Daily");
    // GTD's projects are one section with two tabs of its own, each with its
    // stage, inside GTD's folder of notes that have one.
    let (folder, gtd) = create(&app, &setup("GTD"), "GTD");
    assert_eq!(gtd["folderId"], folder["id"]);
    let projects = gtd["widgets"]
        .as_array()
        .unwrap()
        .iter()
        .find(|widget| widget["title"] == "Projects")
        .unwrap();
    let tabs: Vec<_> = projects["config"]["tabs"]
        .as_array()
        .unwrap()
        .iter()
        .map(|tab| tab["title"].clone())
        .collect();
    assert_eq!(tabs, [json!("Active"), json!("Stalled")]);
    let by_stage = gtd["widgets"]
        .as_array()
        .unwrap()
        .iter()
        .find(|widget| widget["title"] == "By stage")
        .unwrap();
    assert!(
        by_stage["config"]["tabs"]
            .as_array()
            .unwrap()
            .iter()
            .all(|tab| tab["query"]["clauses"][0]["predicate"]
                == json!({"kind": "has", "field": "stage"}))
    );
    let fields = execute(&app, "read_metadata_fields", json!({})).unwrap();
    for key in [
        "para",
        "stage",
        "area",
        "context",
        "waiting_on",
        "reviewed",
        "in_area",
        "project_status",
        "draft_stage",
        "research_status",
        "content_status",
        "channel",
    ] {
        assert!(
            fields
                .as_array()
                .unwrap()
                .iter()
                .any(|field| field["key"] == key),
            "{key} is declared"
        );
    }
}

#[test]
fn a_setup_creates_the_pages_its_task_lists_name() {
    let project = TestProject::new("setup-pages");
    let app = project.application();
    app.initialize_sync().unwrap();
    let (_, home) = create(&app, &setup("GTD"), "Next actions");
    let inbox = home["widgets"]
        .as_array()
        .unwrap()
        .iter()
        .find(|widget| widget["title"] == "Inbox")
        .unwrap();
    // The setup key becomes the new page's ID, and tasks can be captured there.
    let page_id = inbox["config"]["noteId"].as_str().unwrap();
    let page = execute(&app, "read_item", json!({"id": page_id})).unwrap();
    assert_eq!(page["meta"]["type"], "page");
    assert_eq!(page["meta"]["title"], "Inbox");
    execute(
        &app,
        "mutate_note_task",
        json!({"noteId": page_id, "change": {"kind": "create", "text": "Call the plumber"}}),
    )
    .unwrap();
    let mut unknown = setup("GTD");
    unknown["pages"] = json!([]);
    let error = execute(
        &app,
        "create_from_setup",
        json!({"setup": unknown, "title": "Broken"}),
    )
    .unwrap_err()
    .to_string();
    assert!(error.contains("page inbox"), "{error}");
}

#[test]
fn setups_reuse_existing_properties_and_name_templates_in_create_buttons() {
    let project = TestProject::new("setup-reuse");
    let app = project.application();
    app.initialize_sync().unwrap();
    execute(
        &app,
        "create_property",
        json!({"key": "area", "valueType": "select", "options": ["finances", "health", "home", "learning", "writing", "work"]}),
    )
    .unwrap();
    let source = setup("PARA");
    let (first, home) = create(&app, &source, "Second brain");
    // The project's own area, with its extra option, is reused, never replaced.
    let fields = execute(&app, "read_metadata_fields", json!({})).unwrap();
    let area = fields
        .as_array()
        .unwrap()
        .iter()
        .find(|field| field["key"] == "area")
        .unwrap();
    assert!(area["options"].as_array().unwrap().contains(&json!("work")));
    let buttons = home["widgets"]
        .as_array()
        .unwrap()
        .iter()
        .find(|widget| widget["config"]["kind"] == "create_buttons")
        .unwrap();
    let ids = buttons["config"]["templateIds"].as_array().unwrap();
    // The setup's buttons name its templates, now by their new IDs.
    assert_eq!(ids.len(), 3);
    assert_eq!(home["folderId"], first["id"]);
    for id in ids {
        let template = execute(&app, "read_item", json!({"id": id})).unwrap();
        assert_eq!(template["meta"]["type"], "template");
    }
    // Adding the setup again reuses its templates, edits and all, rather
    // than copying them: its buttons name the same ones.
    let project_template = ids[0].as_str().unwrap();
    let read = |id: &str| execute(&app, "read_item", json!({"id": id})).unwrap();
    let template = read(project_template);
    execute(
        &app,
        "update_item_meta",
        json!({"id": project_template, "version": template["version"], "meta": {"title": "My project"}}),
    )
    .unwrap();
    let (_, again) = create(&app, &setup("PARA"), "Another brain");
    let buttons_of = |home: &Value| {
        home["widgets"]
            .as_array()
            .unwrap()
            .iter()
            .find(|widget| widget["config"]["kind"] == "create_buttons")
            .unwrap()["config"]["templateIds"]
            .clone()
    };
    assert_eq!(buttons_of(&again), json!(ids));
    assert_eq!(templates(&app).len(), 3);
    assert_eq!(read(project_template)["meta"]["title"], "My project");
    // One archived since is made again, as the setup has it, in its place.
    let template = read(project_template);
    execute(
        &app,
        "update_item_meta",
        json!({"id": project_template, "version": template["version"], "meta": {"state": "archived"}}),
    )
    .unwrap();
    let (_, third) = create(&app, &setup("PARA"), "Third brain");
    assert_eq!(buttons_of(&third), json!(ids));
    let restored = read(project_template);
    assert_eq!(restored["meta"]["state"], "active");
    assert_eq!(restored["meta"]["title"], "Project");
    assert_eq!(templates(&app).len(), 3);
    // A folder's template is one of the setup's own, named in its buttons.
    let (studio, desk) = create(&app, &setup("Writing studio"), "Studio");
    let buttons = desk["widgets"]
        .as_array()
        .unwrap()
        .iter()
        .find(|widget| widget["config"]["kind"] == "create_buttons")
        .unwrap();
    assert!(
        buttons["config"]["templateIds"]
            .as_array()
            .unwrap()
            .contains(&studio["templateId"])
    );
}

#[test]
fn a_refused_setup_writes_nothing() {
    let project = TestProject::new("setup-refused");
    let app = project.application();
    app.initialize_sync().unwrap();
    let before = templates(&app).len();
    let mut built_in = setup("PARA");
    built_in["properties"]
        .as_array_mut()
        .unwrap()
        .push(json!({"key": "due_date", "valueType": "date"}));
    let mut bad_value = setup("PARA");
    bad_value["templates"][0]["values"]["para"] = json!("someday");
    let mut unknown_key = setup("Journal");
    unknown_key["folder"]["template"] = json!("nowhere");
    let mut with_views = setup("Journal");
    with_views["views"] = json!([{"title": "List", "kind": "list"}]);
    let mut odd_layout = setup("Journal");
    odd_layout["folder"]["layout"] = json!({"kind": "list"});
    let mut no_dashboard = setup("PARA");
    no_dashboard.as_object_mut().unwrap().remove("dashboard");
    let mut elsewhere = setup("PARA");
    elsewhere["dashboard"]["widgets"][0]["folderId"] =
        json!("01a0e2a0-0000-7000-8000-0000000000ff");
    elsewhere["dashboard"]["widgets"][0]["config"] = json!({"kind": "writing_goal"});
    let mut tab_with_id = setup("PARA");
    let section = tab_with_id["dashboard"]["widgets"]
        .as_array_mut()
        .unwrap()
        .iter_mut()
        .find(|widget| widget["config"]["kind"] == "view")
        .unwrap();
    section["config"]["tabs"][0]["id"] = json!("01a0e2a0-0000-7000-8000-0000000000fe");
    for (setup, message) in [
        (built_in, "due_date is built in"),
        (bad_value, "Property para must use a declared option"),
        (unknown_key, "template nowhere, which it does not include"),
        (with_views, "views"),
        (odd_layout, "layout"),
        (no_dashboard, "dashboard"),
        (elsewhere, "active smart folder"),
        (tab_with_id, "take no ID"),
    ] {
        let error = execute(
            &app,
            "create_from_setup",
            json!({"setup": setup, "title": "Refused"}),
        )
        .unwrap_err()
        .to_string();
        assert!(error.contains(message), "{error}");
    }
    assert_eq!(templates(&app).len(), before);
    let fields = execute(&app, "read_metadata_fields", json!({})).unwrap();
    assert!(
        !fields
            .as_array()
            .unwrap()
            .iter()
            .any(|field| field["key"] == "para")
    );
    let error = execute(
        &app,
        "create_from_setup",
        json!({"setup": {"format": "something-else"}, "title": "Nope"}),
    )
    .unwrap_err()
    .to_string();
    assert!(error.contains("not a valid setup"), "{error}");
}

#[test]
fn setup_commit_rejects_changed_reused_declarations_without_publishing_partial_items() {
    let project = TestProject::new("setup-stale-declaration");
    let app = project.application();
    app.initialize_sync().unwrap();
    execute(
        &app,
        "create_property",
        json!({"key":"para","valueType":"select","options":["area","project","resource"]}),
    )
    .unwrap();
    let store = app.database().unwrap();
    let prepared = crate::application::setups::prepare(&store, &setup("PARA"), "My PARA").unwrap();
    execute(
        &app,
        "update_property_options",
        json!({"key":"para","valueType":"select","options":["other"]}),
    )
    .unwrap();
    let state = || {
        store
            .read(|tx| {
                Ok((
                    tx.query_row::<i64, _, _>(
                        "SELECT generation FROM project_state WHERE singleton=1",
                        [],
                        |row| row.get(0),
                    )?,
                    tx.query_row::<i64, _, _>("SELECT count(*) FROM item", [], |row| row.get(0))?,
                ))
            })
            .unwrap()
    };
    let before = state();
    assert!(matches!(
        prepared.commit(&store),
        Err(crate::store::Error::RevisionConflict)
    ));
    assert_eq!(state(), before);
    // Asked for again, the setup is prepared from the changed property, which
    // it reuses with its new options.
    execute(
        &app,
        "create_from_setup",
        json!({"setup": setup("PARA"), "title": "My PARA"}),
    )
    .unwrap();
    assert!(state().1 > before.1);
}
