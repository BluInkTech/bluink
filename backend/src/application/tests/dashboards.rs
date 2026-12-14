// SPDX-License-Identifier: MPL-2.0
// Copyright (c) 2023–2026 BluInk

use super::*;

fn started(name: &str) -> (TestProject, Application) {
    let project = TestProject::new(name);
    let app = project.application();
    app.initialize_sync().unwrap();
    (project, app)
}

fn error(app: &Application, name: &str, body: Value) -> String {
    execute(app, name, body).unwrap_err().to_string()
}

fn id() -> String {
    uuid::Uuid::now_v7().to_string()
}

fn dashboards(app: &Application) -> Vec<Value> {
    execute(app, "list_dashboards", json!({}))
        .unwrap()
        .as_array()
        .unwrap()
        .clone()
}

/// A new folder, which has its Overview inside it.
fn create_folder(app: &Application, title: &str) -> Value {
    execute(
        app,
        "create_smart_folder",
        json!({"title": title, "query": {"version":1,"clauses":[{"polarity":"required","predicate":{"kind":"has","field":"status"}}],"sort":[]}}),
    )
    .unwrap()["folder"]
        .clone()
}

/// A Notes section drawing on `folder` with one tab of each of `kinds`.
fn section(folder: &Value, kinds: &[&str]) -> Value {
    let tabs: Vec<_> = kinds
        .iter()
        .map(|kind| json!({"id": id(), "title": format!("By {kind}"), "kind": kind}))
        .collect();
    json!({"id": id(), "title": "Notes", "folderId": folder, "config": {"kind": "view", "tabs": tabs}})
}

fn all_notes(app: &Application) -> Value {
    execute(app, "list_smart_folders", json!({})).unwrap()[0].clone()
}

/// The titles of the active dashboards inside `folder`, in their order.
fn titles_in(app: &Application, folder: &Value) -> Vec<Value> {
    let mut inside: Vec<Value> = dashboards(app)
        .into_iter()
        .filter(|dashboard| dashboard["folderId"] == *folder)
        .collect();
    inside.sort_by(|left, right| left["position"].as_str().cmp(&right["position"].as_str()));
    inside
        .iter()
        .map(|dashboard| dashboard["title"].clone())
        .collect()
}

#[test]
#[expect(
    clippy::too_many_lines,
    reason = "One dashboard goes through each operation in order, so each step's state stays visible."
)]
fn dashboards_live_inside_a_folder_in_their_order_there() {
    let (project, app) = started("dashboard-records");
    let all = dashboards(&app);
    assert_eq!(all.len(), 2);
    let today = &all[0];
    let all_notes = all_notes(&app);
    assert_eq!(today["title"], "Today");
    assert_eq!(today["state"], "active");
    assert_eq!(today["folderId"], all_notes["id"]);
    assert_eq!(today["meta"]["type"], "dashboard");
    assert_ne!(
        today["widgets"].as_array().unwrap().as_slice(),
        [] as [Value; 0]
    );
    assert!(today.get("description").is_none());

    // A dashboard goes inside an active smart folder, which it must name.
    let folder = create_folder(&app, "Projects");
    for (body, message) in [
        (json!({"title": "Desk"}), "folderId"),
        (
            json!({"title": "Desk", "folderId": "01a0e2a0-0000-7000-8000-0000000000ff"}),
            "active smart folder",
        ),
        (
            json!({"title": "Desk", "folderId": today["id"]}),
            "active smart folder",
        ),
        (json!({"title": "Desk", "folderId": "home"}), "smart folder"),
    ] {
        let failure = error(&app, "create_dashboard", body.clone());
        assert!(failure.contains(message), "{body}: {failure}");
    }
    let review = execute(
        &app,
        "create_dashboard",
        json!({"folderId": folder["id"], "title": "Weekly review", "description": "Fridays, before lunch.", "widgets": [section(&folder["id"], &["table", "board"])]}),
    )
    .unwrap();
    assert_eq!(review["title"], "Weekly review");
    assert_eq!(review["folderId"], folder["id"]);
    assert_eq!(review["description"], "Fridays, before lunch.");
    assert_eq!(review["widgets"][0]["folderId"], folder["id"]);
    assert_eq!(
        review["widgets"][0]["config"]["tabs"]
            .as_array()
            .unwrap()
            .len(),
        2
    );
    // Its place is among its own folder's dashboards.
    let plan = execute(
        &app,
        "create_dashboard",
        json!({"folderId": folder["id"], "title": "Plan", "place": {"kind": "first"}}),
    )
    .unwrap();
    assert_eq!(plan["widgets"], json!([]));
    let morning = execute(
        &app,
        "create_dashboard",
        json!({"folderId": all_notes["id"], "title": "Morning", "place": {"kind": "after", "id": today["id"]}}),
    )
    .unwrap();
    assert_eq!(
        titles_in(&app, &folder["id"]),
        [json!("Plan"), json!("Overview"), json!("Weekly review")]
    );
    assert_eq!(
        titles_in(&app, &all_notes["id"]),
        [json!("Today"), json!("Morning"), json!("Writing")]
    );
    // A sibling in another folder is no place to go after.
    assert!(
        error(
            &app,
            "create_dashboard",
            json!({"folderId": folder["id"], "title": "Lost", "place": {"kind": "after", "id": today["id"]}})
        )
        .contains("sibling")
    );

    // Title, line, widgets and place change; null clears the line.
    let moved = execute(
        &app,
        "update_dashboard",
        json!({"id": review["id"], "version": review["version"], "title": "Review", "place": {"kind": "first"}}),
    )
    .unwrap();
    assert_eq!(moved["title"], "Review");
    assert_eq!(moved["folderId"], folder["id"]);
    assert_eq!(moved["description"], "Fridays, before lunch.");
    assert_eq!(
        titles_in(&app, &folder["id"]),
        [json!("Review"), json!("Plan"), json!("Overview")]
    );
    let cleared = execute(
        &app,
        "update_dashboard",
        json!({"id": review["id"], "version": moved["version"], "description": null, "widgets": []}),
    )
    .unwrap();
    assert!(cleared.get("description").is_none());
    assert_eq!(cleared["widgets"], json!([]));
    assert!(
        error(
            &app,
            "update_dashboard",
            json!({"id": review["id"], "version": moved["version"], "title": "Stale"})
        )
        .contains("changed since it was read")
    );
    // Moving it to another folder puts it last there, or where it is placed.
    let relocated = execute(
        &app,
        "update_dashboard",
        json!({"id": review["id"], "version": cleared["version"], "folderId": all_notes["id"]}),
    )
    .unwrap();
    assert_eq!(relocated["folderId"], all_notes["id"]);
    assert_eq!(
        titles_in(&app, &folder["id"]),
        [json!("Plan"), json!("Overview")]
    );
    assert_eq!(
        titles_in(&app, &all_notes["id"]),
        [
            json!("Today"),
            json!("Morning"),
            json!("Writing"),
            json!("Review")
        ]
    );
    let back = execute(
        &app,
        "update_dashboard",
        json!({"id": review["id"], "version": relocated["version"], "folderId": folder["id"], "place": {"kind": "after", "id": plan["id"]}}),
    )
    .unwrap();
    assert_eq!(back["folderId"], folder["id"]);
    assert_eq!(
        titles_in(&app, &folder["id"]),
        [json!("Plan"), json!("Review"), json!("Overview")]
    );
    assert_eq!(
        titles_in(&app, &all_notes["id"]),
        [json!("Today"), json!("Morning"), json!("Writing")]
    );
    // Only into an active smart folder.
    assert!(
        error(
            &app,
            "update_dashboard",
            json!({"id": review["id"], "version": back["version"], "folderId": morning["id"]})
        )
        .contains("active smart folder")
    );
    for (body, message) in [
        (json!({"title": ""}), "title"),
        (json!({"title": "Two\nlines"}), "title"),
        (
            json!({"title": "Desk", "description": "x".repeat(281)}),
            "one line",
        ),
        (
            json!({"title": "Desk", "description": " Padded"}),
            "one line",
        ),
    ] {
        let mut body = body;
        body["folderId"] = folder["id"].clone();
        let failure = error(&app, "create_dashboard", body.clone());
        assert!(failure.contains(message), "{body}: {failure}");
    }
    // Its appearance lives in its metadata, as a folder's does.
    let iconned = execute(
        &app,
        "update_item_meta",
        json!({"id": back["id"], "version": back["version"], "meta": {"icon": {"kind": "emoji", "value": "📅"}, "color": "green"}}),
    )
    .unwrap();
    let read = execute(&app, "read_dashboard", json!({"id": review["id"]})).unwrap();
    assert_eq!(read["meta"]["icon"]["value"], "📅");
    assert_eq!(read["meta"]["color"], "green");
    assert_eq!(read["version"], iconned["version"]);

    // Archived dashboards are read but not listed.
    execute(
        &app,
        "archive_dashboard",
        json!({"id": plan["id"], "version": plan["version"]}),
    )
    .unwrap();
    assert_eq!(
        execute(&app, "read_dashboard", json!({"id": plan["id"]})).unwrap()["state"],
        "archived"
    );
    // Today, Writing, Morning, the folder's Overview and Review.
    assert_eq!(dashboards(&app).len(), 5);
    assert_eq!(
        execute(
            &app,
            "read_dashboard",
            json!({"id": "01a0e2a0-0000-7000-8000-0000000000ff"})
        )
        .unwrap(),
        Value::Null
    );
    // A dashboard is not a folder, nor a folder a dashboard.
    assert_eq!(
        execute(&app, "read_dashboard", json!({"id": folder["id"]})).unwrap(),
        Value::Null
    );
    assert!(
        execute(
            &app,
            "archive_dashboard",
            json!({"id": folder["id"], "version": folder["version"]})
        )
        .is_err()
    );
    app.stop_sync().unwrap();
    project.close().unwrap();
}

#[test]
fn any_dashboard_can_be_archived_even_the_last() {
    let (project, app) = started("last-dashboard");
    let [today, writing] = <[Value; 2]>::try_from(dashboards(&app)).unwrap();
    assert_eq!(all_notes(&app)["defaultDashboardId"], today["id"]);
    // A folder's default can be archived; the folder then opens on its first.
    execute(
        &app,
        "archive_dashboard",
        json!({"id": today["id"], "version": today["version"]}),
    )
    .unwrap();
    assert_eq!(all_notes(&app)["defaultDashboardId"], writing["id"]);
    execute(
        &app,
        "archive_dashboard",
        json!({"id": writing["id"], "version": writing["version"]}),
    )
    .unwrap();
    assert_eq!(dashboards(&app).len(), 0);
    assert!(all_notes(&app).get("defaultDashboardId").is_none());
    // Restoring it brings it back inside All notes, its default again.
    let archived = execute(&app, "read_dashboard", json!({"id": today["id"]})).unwrap();
    execute(
        &app,
        "update_item_meta",
        json!({"id": today["id"], "version": archived["version"], "meta": {"state": "active"}}),
    )
    .unwrap();
    assert_eq!(dashboards(&app)[0]["folderId"], all_notes(&app)["id"]);
    assert_eq!(all_notes(&app)["defaultDashboardId"], today["id"]);
    app.stop_sync().unwrap();
    project.close().unwrap();
}

#[test]
#[expect(
    clippy::too_many_lines,
    reason = "The start page goes through each choice and fallback in order."
)]
fn the_start_page_names_a_folder_or_a_dashboard_and_falls_back_to_all_notes() {
    let (project, app) = started("start-page");
    let today = dashboards(&app)[0].clone();
    let all_notes = all_notes(&app);
    let start = |app: &Application| {
        execute(app, "read_project_context", json!({})).unwrap()["startPage"].clone()
    };
    let context = execute(&app, "read_project_context", json!({})).unwrap();
    assert_eq!(
        context["startPage"],
        json!({"kind": "dashboard", "id": today["id"]})
    );
    assert!(context.get("startDashboardId").is_none());

    let folder = create_folder(&app, "Drafts");
    let desk = execute(
        &app,
        "create_dashboard",
        json!({"folderId": folder["id"], "title": "Desk"}),
    )
    .unwrap();
    // Each kind names its own records, active.
    for page in [
        json!({"kind": "dashboard", "id": folder["id"]}),
        json!({"kind": "folder", "id": desk["id"]}),
        json!({"kind": "folder", "id": "01a0e2a0-0000-7000-8000-0000000000ff"}),
    ] {
        let failure = error(&app, "set_start_page", json!({"page": page}));
        assert!(failure.contains("start page"), "{failure}");
    }
    for body in [
        json!({"page": {"kind": "view", "id": desk["id"]}}),
        json!({"page": {"kind": "folder", "id": "home"}}),
        json!({"id": desk["id"]}),
    ] {
        assert!(
            execute(&app, "set_start_page", body.clone()).is_err(),
            "{body}"
        );
    }
    assert!(execute(&app, "set_start_dashboard", json!({"id": desk["id"]})).is_err());

    let chosen = execute(
        &app,
        "set_start_page",
        json!({"page": {"kind": "folder", "id": folder["id"]}}),
    )
    .unwrap();
    assert_eq!(
        chosen["startPage"],
        json!({"kind": "folder", "id": folder["id"]})
    );
    let chosen = execute(
        &app,
        "set_start_page",
        json!({"page": {"kind": "dashboard", "id": desk["id"]}}),
    )
    .unwrap();
    assert_eq!(
        chosen["startPage"],
        json!({"kind": "dashboard", "id": desk["id"]})
    );
    // Choosing it again changes nothing.
    assert_eq!(
        execute(
            &app,
            "set_start_page",
            json!({"page": {"kind": "dashboard", "id": desk["id"]}})
        )
        .unwrap(),
        chosen
    );
    // Archiving the start page falls back to All notes' first dashboard.
    execute(
        &app,
        "archive_dashboard",
        json!({"id": desk["id"], "version": desk["version"]}),
    )
    .unwrap();
    assert_eq!(start(&app), json!({"kind": "dashboard", "id": today["id"]}));
    let morning = execute(
        &app,
        "create_dashboard",
        json!({"folderId": all_notes["id"], "title": "Morning", "place": {"kind": "first"}}),
    )
    .unwrap();
    assert_eq!(
        start(&app),
        json!({"kind": "dashboard", "id": morning["id"]})
    );
    // An archived dashboard cannot be chosen.
    assert!(
        error(
            &app,
            "set_start_page",
            json!({"page": {"kind": "dashboard", "id": desk["id"]}})
        )
        .contains("start page")
    );
    // A folder chosen and then archived falls back too.
    let folder = execute(&app, "list_smart_folders", json!({})).unwrap()[1].clone();
    execute(
        &app,
        "set_start_page",
        json!({"page": {"kind": "folder", "id": folder["id"]}}),
    )
    .unwrap();
    execute(
        &app,
        "archive_smart_folder",
        json!({"id": folder["id"], "version": folder["version"]}),
    )
    .unwrap();
    assert_eq!(
        start(&app),
        json!({"kind": "dashboard", "id": morning["id"]})
    );
    // With no dashboard inside All notes, All notes itself opens.
    for dashboard in dashboards(&app) {
        execute(
            &app,
            "archive_dashboard",
            json!({"id": dashboard["id"], "version": dashboard["version"]}),
        )
        .unwrap();
    }
    assert_eq!(
        start(&app),
        json!({"kind": "folder", "id": all_notes["id"]})
    );
    app.stop_sync().unwrap();
    project.close().unwrap();
}

#[test]
fn sections_draw_on_active_folders_and_keep_ones_that_go_later() {
    let (project, app) = started("dashboard-sections");
    let all_notes = all_notes(&app)["id"].clone();
    let folder = create_folder(&app, "Projects");
    let other = create_folder(&app, "Areas");
    let missing = json!("01a0e2a0-0000-7000-8000-0000000000ff");
    let today = dashboards(&app)[0]["id"].clone();
    for widget in [
        section(&missing, &["list"]),
        json!({"id": id(), "folderId": missing, "config": {"kind": "writing_goal"}}),
        // A dashboard's ID is not a folder's.
        section(&today, &["list"]),
    ] {
        let failure = error(
            &app,
            "create_dashboard",
            json!({"folderId": all_notes, "title": "Desk", "widgets": [widget]}),
        );
        assert!(failure.contains("active smart folder"), "{failure}");
    }
    // A section naming no folder draws on the dashboard's.
    let desk = execute(
        &app,
        "create_dashboard",
        json!({"folderId": all_notes, "title": "Desk", "widgets": [
            section(&folder["id"], &["table"]),
            {"id": id(), "config": {"kind": "writing_goal"}}
        ]}),
    )
    .unwrap();
    assert!(desk["widgets"][1].get("folderId").is_none());
    // Archiving a folder a section names never changes a dashboard inside
    // another folder.
    execute(
        &app,
        "archive_smart_folder",
        json!({"id": folder["id"], "version": folder["version"]}),
    )
    .unwrap();
    let unchanged = execute(&app, "read_dashboard", json!({"id": desk["id"]})).unwrap();
    assert_eq!(unchanged["version"], desk["version"]);
    assert_eq!(unchanged["state"], "active");
    assert_eq!(unchanged["widgets"][0]["folderId"], folder["id"]);
    // The dashboard can still be saved, even with another section on it.
    let renamed = execute(
        &app,
        "update_dashboard",
        json!({"id": desk["id"], "version": desk["version"], "title": "My desk"}),
    )
    .unwrap();
    let mut widgets = renamed["widgets"].as_array().unwrap().clone();
    widgets.push(section(&folder["id"], &["board"]));
    let saved = execute(
        &app,
        "update_dashboard",
        json!({"id": desk["id"], "version": renamed["version"], "widgets": widgets}),
    )
    .unwrap();
    // A folder it did not name before must be active.
    execute(
        &app,
        "archive_smart_folder",
        json!({"id": other["id"], "version": other["version"]}),
    )
    .unwrap();
    widgets.push(section(&other["id"], &["list"]));
    assert!(
        error(
            &app,
            "update_dashboard",
            json!({"id": desk["id"], "version": saved["version"], "widgets": widgets})
        )
        .contains("active smart folder")
    );
    app.stop_sync().unwrap();
    project.close().unwrap();
}

#[test]
fn notes_sections_hold_their_own_tabs() {
    let (project, app) = started("dashboard-tabs");
    let folder = create_folder(&app, "Projects");
    let tabs = |tabs: Value| json!({"folderId": folder["id"], "title": "Desk", "widgets": [{"id": id(), "config": {"kind": "view", "tabs": tabs}}]});
    let made = execute(
        &app,
        "create_dashboard",
        tabs(json!([
            {"id": id(), "title": "Active", "kind": "table", "table": {"columns": [{"field": "title"}]},
             "query": {"version": 1, "clauses": [], "sort": []}},
            {"id": id(), "title": "Pipeline", "kind": "board", "board": {"groupBy": "meta.status"}},
            {"id": id(), "title": "Due", "kind": "calendar", "field": "meta.due_date"}
        ])),
    )
    .unwrap();
    let saved = &made["widgets"][0]["config"]["tabs"];
    assert_eq!(saved[0]["table"]["columns"][0]["field"], "title");
    assert_eq!(saved[1]["board"]["groupBy"], "meta.status");
    assert_eq!(saved[2]["field"], "meta.due_date");
    // A new dashboard never changes the folder, which still opens on its
    // Overview.
    let folders = execute(&app, "list_smart_folders", json!({})).unwrap();
    assert_eq!(
        folders[1]["defaultDashboardId"],
        folder["defaultDashboardId"]
    );
    assert_ne!(folders[1]["defaultDashboardId"], made["id"]);
    assert_eq!(folders[1]["version"], folder["version"]);
    let twin = id();
    let thirteen: Vec<_> = (0..13)
        .map(|n| json!({"id": id(), "title": format!("Tab {n}"), "kind": "list"}))
        .collect();
    for (bad, message) in [
        (json!([]), "tabs"),
        (json!(thirteen), "tabs"),
        (
            json!([{"id": twin, "title": "A", "kind": "list"}, {"id": twin, "title": "B", "kind": "list"}]),
            "tabs",
        ),
        (json!([{"id": id(), "title": "", "kind": "list"}]), "tabs"),
        (
            json!([{"id": id(), "title": "Due", "kind": "calendar", "field": ""}]),
            "date field",
        ),
        (
            json!([{"id": id(), "title": "Desk", "kind": "dashboard", "widgets": []}]),
            "",
        ),
    ] {
        let failure = error(&app, "create_dashboard", tabs(bad.clone()));
        assert!(failure.contains(message), "{bad}: {failure}");
    }
    app.stop_sync().unwrap();
    project.close().unwrap();
}

#[test]
fn links_open_active_folders_notes_and_dashboards_and_keep_ones_that_go_later() {
    let (project, app) = started("dashboard-links");
    let folder = create_folder(&app, "Drafts");
    let note = execute(
        &app,
        "create_item",
        json!({"meta": {"type": "page", "title": "Index note"}, "content": {"document": {"type": "doc", "content": [{"type": "paragraph"}]}}}),
    )
    .unwrap();
    let today = dashboards(&app)[0].clone();
    let missing = json!("01a0e2a0-0000-7000-8000-0000000000fe");
    let links = |links: Value| json!({"folderId": folder["id"], "title": "Index", "widgets": [{"id": id(), "config": {"kind": "links", "links": links}}]});
    for (target, noun) in [
        (json!({"kind": "note", "id": missing}), "active note"),
        (
            json!({"kind": "dashboard", "id": missing}),
            "active dashboard",
        ),
        // A folder's ID is not a dashboard's, nor a note's a folder's.
        (
            json!({"kind": "dashboard", "id": folder["id"]}),
            "active dashboard",
        ),
        (
            json!({"kind": "folder", "id": note["id"]}),
            "active smart folder",
        ),
    ] {
        let message = error(&app, "create_dashboard", links(json!([{"target": target}])));
        assert!(message.contains(noun), "{message}");
    }
    // Views are gone, so no link opens one.
    assert!(
        execute(
            &app,
            "create_dashboard",
            links(json!([{"target": {"kind": "view", "id": missing}}]))
        )
        .is_err()
    );
    let index = execute(
        &app,
        "create_dashboard",
        links(json!([
            {"target": {"kind": "folder", "id": folder["id"]}, "label": "Planning"},
            {"target": {"kind": "note", "id": note["id"]}},
            {"target": {"kind": "dashboard", "id": today["id"]}, "label": "Back to today"},
        ])),
    )
    .unwrap();
    assert_eq!(
        index["widgets"][0]["config"]["links"][2],
        json!({"target": {"kind": "dashboard", "id": today["id"]}, "label": "Back to today"})
    );
    // The note goes; the link stays, and reordering keeps it.
    execute(
        &app,
        "update_item_meta",
        json!({"id": note["id"], "version": note["version"], "meta": {"state": "archived"}}),
    )
    .unwrap();
    let mut widgets = index["widgets"].clone();
    widgets[0]["config"]["links"]
        .as_array_mut()
        .unwrap()
        .reverse();
    let reordered = execute(
        &app,
        "update_dashboard",
        json!({"id": index["id"], "version": index["version"], "widgets": widgets}),
    )
    .unwrap();
    assert_eq!(
        reordered["widgets"][0]["config"]["links"][1]["target"]["id"],
        note["id"]
    );
    app.stop_sync().unwrap();
    project.close().unwrap();
}
