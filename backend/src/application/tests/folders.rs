// SPDX-License-Identifier: MPL-2.0
// Copyright (c) 2023–2026 BluInk

use super::*;

const EMPTY: &str = r#"{"version":1,"clauses":[],"sort":[]}"#;

fn empty() -> Value {
    serde_json::from_str(EMPTY).unwrap()
}

fn drafts() -> Value {
    json!({"version":1,"clauses":[{"polarity":"required","predicate":{"kind":"field","field":"status","operator":"match","value":"draft"}}],"sort":[]})
}

fn started(name: &str) -> (TestProject, Application) {
    let project = TestProject::new(name);
    let app = project.application();
    app.initialize_sync().unwrap();
    (project, app)
}

fn error(app: &Application, name: &str, body: Value) -> String {
    execute(app, name, body).unwrap_err().to_string()
}

fn all_notes(app: &Application) -> Value {
    execute(app, "list_smart_folders", json!({})).unwrap()[0].clone()
}

/// A new folder, which has its Overview inside it.
fn create_folder(app: &Application, title: &str) -> Value {
    execute(
        app,
        "create_smart_folder",
        json!({"title": title, "query": drafts()}),
    )
    .unwrap()["folder"]
        .clone()
}

fn dashboards(app: &Application) -> Vec<Value> {
    execute(app, "list_dashboards", json!({}))
        .unwrap()
        .as_array()
        .unwrap()
        .clone()
}

fn read_dashboard(app: &Application, id: &Value) -> Value {
    execute(app, "read_dashboard", json!({"id": id})).unwrap()
}

fn create_dashboard(app: &Application, folder: &Value, title: &str) -> Value {
    execute(
        app,
        "create_dashboard",
        json!({"folderId": folder, "title": title}),
    )
    .unwrap()
}

#[test]
fn all_notes_is_built_in_and_keeps_its_name_rules_and_place() {
    let (project, app) = started("all-notes");
    let all = all_notes(&app);
    assert_eq!(all["builtin"], "all_notes");
    assert_eq!(all["title"], "All notes");
    assert_eq!(all["query"], empty());
    assert!(all.get("layout").is_none());
    assert!(all.get("views").is_none());
    // It opens on Today, the starter's first dashboard inside it.
    let [today, writing] = <[Value; 2]>::try_from(dashboards(&app)).unwrap();
    assert_eq!(today["title"], "Today");
    assert_eq!(writing["title"], "Writing");
    assert_eq!(all["defaultDashboardId"], today["id"]);
    let (id, version) = (&all["id"], &all["version"]);
    for (body, message) in [
        (
            json!({"id": id, "version": version, "title": "Everything"}),
            "renamed",
        ),
        (
            json!({"id": id, "version": version, "query": drafts()}),
            "rules",
        ),
    ] {
        let failure = error(&app, "update_smart_folder", body);
        assert!(failure.contains(message), "{failure}");
    }
    assert!(
        error(
            &app,
            "archive_smart_folder",
            json!({"id": id, "version": version})
        )
        .contains("cannot be archived")
    );
    assert!(
        error(
            &app,
            "update_item_meta",
            json!({"id": id, "version": version, "meta": {"state": "archived"}})
        )
        .contains("cannot be archived")
    );
    // Its calendar and template can be chosen, and cleared again.
    let template = "01a0e2a0-0000-7000-8000-0000000000a1";
    let chosen = execute(
        &app,
        "update_smart_folder",
        json!({"id": id, "version": version, "calendarField": "meta.due_date", "templateId": template}),
    )
    .unwrap();
    assert_eq!(chosen["calendarField"], "meta.due_date");
    assert_eq!(chosen["templateId"], template);
    let cleared = execute(
        &app,
        "update_smart_folder",
        json!({"id": id, "version": chosen["version"], "calendarField": null}),
    )
    .unwrap();
    assert!(cleared.get("calendarField").is_none());
    assert_eq!(cleared["templateId"], template);
    // Its default changes as any folder's does.
    let writes = execute(
        &app,
        "update_smart_folder",
        json!({"id": id, "version": cleared["version"], "defaultDashboardId": writing["id"]}),
    )
    .unwrap();
    assert_eq!(writes["defaultDashboardId"], writing["id"]);
    // Another All notes cannot be made, nor a folder outside create_smart_folder.
    assert!(
        error(
            &app,
            "create_item",
            json!({"meta": {"type": "smart_folder", "title": "Second"}, "content": {"query": empty(), "position": "z", "builtin": "all_notes"}})
        )
        .contains("create_smart_folder")
    );
    app.stop_sync().unwrap();
    project.close().unwrap();
}

#[test]
#[expect(
    clippy::too_many_lines,
    reason = "One folder goes through each change of its default in order, so each step's state stays visible."
)]
fn making_a_folder_makes_its_overview_which_it_opens_on() {
    let (project, app) = started("folder-overview");
    let made = execute(
        &app,
        "create_smart_folder",
        json!({"title": "Drafts", "query": drafts()}),
    )
    .unwrap();
    let (folder, overview) = (&made["folder"], &made["dashboard"]);
    assert_eq!(folder["query"], drafts());
    assert!(folder.get("layout").is_none());
    // The Overview is inside it, holding one Notes section that lists its
    // notes, and the folder opens on it.
    assert_eq!(overview["title"], "Overview");
    assert_eq!(overview["folderId"], folder["id"]);
    assert_eq!(overview["state"], "active");
    assert_eq!(folder["defaultDashboardId"], overview["id"]);
    let widgets = overview["widgets"].as_array().unwrap();
    assert_eq!(widgets.len(), 1);
    assert!(widgets[0].get("title").is_none());
    assert!(widgets[0].get("folderId").is_none());
    let tabs = widgets[0]["config"]["tabs"].as_array().unwrap();
    assert_eq!(widgets[0]["config"]["kind"], "view");
    assert_eq!(tabs.len(), 1);
    assert_eq!(tabs[0]["title"], "List");
    assert_eq!(tabs[0]["kind"], "list");
    assert!(tabs[0].get("query").is_none());
    // New folders go last.
    let folders = execute(&app, "list_smart_folders", json!({})).unwrap();
    assert_eq!(folders[1]["id"], folder["id"]);
    assert_eq!(folders[1]["defaultDashboardId"], overview["id"]);
    assert!(folders[0]["position"].as_str() < folders[1]["position"].as_str());
    let first = execute(
        &app,
        "create_smart_folder",
        json!({"title": "Ideas", "query": empty(), "place": {"kind": "first"}}),
    )
    .unwrap();
    let folders = execute(&app, "list_smart_folders", json!({})).unwrap();
    assert_eq!(folders[0]["id"], first["folder"]["id"]);
    assert_eq!(first["dashboard"]["folderId"], first["folder"]["id"]);
    // A folder has no layout of its own.
    assert!(
        execute(
            &app,
            "create_smart_folder",
            json!({"title": "Odd", "query": empty(), "layout": {"kind": "list"}})
        )
        .is_err()
    );

    // Its default is an active dashboard inside it.
    let id = &folder["id"];
    let review = execute(
        &app,
        "create_dashboard",
        json!({"folderId": id, "title": "Review"}),
    )
    .unwrap();
    let today = &dashboards(&app)[0];
    assert_eq!(today["title"], "Today");
    let archived = execute(
        &app,
        "create_dashboard",
        json!({"folderId": id, "title": "Gone"}),
    )
    .unwrap();
    execute(
        &app,
        "archive_dashboard",
        json!({"id": archived["id"], "version": archived["version"]}),
    )
    .unwrap();
    for target in [
        today["id"].clone(),
        archived["id"].clone(),
        json!("01a0e2a0-0000-7000-8000-0000000000ff"),
        first["dashboard"]["id"].clone(),
    ] {
        let failure = error(
            &app,
            "update_smart_folder",
            json!({"id": id, "version": folder["version"], "defaultDashboardId": target}),
        );
        assert!(
            failure.contains("dashboard inside it"),
            "{target}: {failure}"
        );
    }
    assert!(
        error(
            &app,
            "update_smart_folder",
            json!({"id": id, "version": folder["version"], "defaultDashboardId": "review"}),
        )
        .contains("item ID")
    );
    let chosen = execute(
        &app,
        "update_smart_folder",
        json!({"id": id, "version": folder["version"], "defaultDashboardId": review["id"]}),
    )
    .unwrap();
    assert_eq!(chosen["defaultDashboardId"], review["id"]);
    assert_eq!(chosen["position"], folder["position"]);
    // Leaving it out keeps it; null clears it, so the folder opens on its
    // first dashboard by place.
    let renamed = execute(
        &app,
        "update_smart_folder",
        json!({"id": id, "version": chosen["version"], "title": "Pieces"}),
    )
    .unwrap();
    assert_eq!(renamed["title"], "Pieces");
    assert_eq!(renamed["defaultDashboardId"], review["id"]);
    let cleared = execute(
        &app,
        "update_smart_folder",
        json!({"id": id, "version": renamed["version"], "defaultDashboardId": null}),
    )
    .unwrap();
    assert_eq!(cleared["defaultDashboardId"], overview["id"]);
    let chosen = execute(
        &app,
        "update_smart_folder",
        json!({"id": id, "version": cleared["version"], "defaultDashboardId": review["id"]}),
    )
    .unwrap();
    // Archiving the default is allowed; the folder then opens on its first,
    // and can still be saved.
    let review = execute(&app, "read_dashboard", json!({"id": review["id"]})).unwrap();
    execute(
        &app,
        "archive_dashboard",
        json!({"id": review["id"], "version": review["version"]}),
    )
    .unwrap();
    let folders = execute(&app, "list_smart_folders", json!({})).unwrap();
    assert_eq!(folders[2]["id"], *id);
    assert_eq!(folders[2]["defaultDashboardId"], overview["id"]);
    let renamed = execute(
        &app,
        "update_smart_folder",
        json!({"id": id, "version": chosen["version"], "title": "Drafts"}),
    )
    .unwrap();
    assert_eq!(renamed["defaultDashboardId"], overview["id"]);
    // Restored, it is the default again.
    let review = execute(&app, "read_dashboard", json!({"id": review["id"]})).unwrap();
    execute(
        &app,
        "update_item_meta",
        json!({"id": review["id"], "version": review["version"], "meta": {"state": "active"}}),
    )
    .unwrap();
    assert_eq!(
        execute(&app, "list_smart_folders", json!({})).unwrap()[2]["defaultDashboardId"],
        review["id"]
    );
    // Moved to another folder, it is no longer this one's.
    let review = execute(&app, "read_dashboard", json!({"id": review["id"]})).unwrap();
    execute(
        &app,
        "update_dashboard",
        json!({"id": review["id"], "version": review["version"], "folderId": first["folder"]["id"]}),
    )
    .unwrap();
    let folders = execute(&app, "list_smart_folders", json!({})).unwrap();
    assert_eq!(folders[2]["defaultDashboardId"], overview["id"]);
    assert_eq!(folders[0]["defaultDashboardId"], first["dashboard"]["id"]);
    // A folder with no active dashboards names none.
    let overview = execute(&app, "read_dashboard", json!({"id": overview["id"]})).unwrap();
    execute(
        &app,
        "archive_dashboard",
        json!({"id": overview["id"], "version": overview["version"]}),
    )
    .unwrap();
    let folders = execute(&app, "list_smart_folders", json!({})).unwrap();
    assert!(folders[2].get("defaultDashboardId").is_none());
    // A layout is no longer a folder's, in a request or a stored record.
    assert!(
        execute(
            &app,
            "update_smart_folder",
            json!({"id": id, "version": renamed["version"], "layout": {"kind": "list"}})
        )
        .is_err()
    );
    assert!(
        error(
            &app,
            "update_item",
            json!({"id": id, "version": renamed["version"], "meta": {}, "content": {
                "query": drafts(), "position": renamed["position"], "layout": {"kind": "list"}}})
        )
        .contains("layout")
    );
    // Views are gone, as records and as operations.
    for operation in ["create_view", "read_view", "update_view", "archive_view"] {
        assert!(
            error(&app, operation, json!({"id": id})).contains("Unknown"),
            "{operation}"
        );
    }
    assert!(
        execute(
            &app,
            "create_item",
            json!({"meta": {"type": "view", "title": "List"}, "content": {"folderId": id, "position": "i", "kind": "list"}})
        )
        .is_err()
    );
    app.stop_sync().unwrap();
    project.close().unwrap();
}

#[test]
fn archiving_a_folder_archives_its_dashboards_and_restoring_it_restores_them() {
    let (project, app) = started("folder-cascade");
    let folder = create_folder(&app, "Drafts");
    let overview = folder["defaultDashboardId"].clone();
    let review = create_dashboard(&app, &folder["id"], "Review");
    let plan = create_dashboard(&app, &folder["id"], "Plan");
    let elsewhere = create_dashboard(&app, &all_notes(&app)["id"], "Elsewhere");
    let archived = execute(
        &app,
        "archive_smart_folder",
        json!({"id": folder["id"], "version": folder["version"]}),
    )
    .unwrap();
    for dashboard in [&overview, &review["id"], &plan["id"]] {
        assert_eq!(read_dashboard(&app, dashboard)["state"], "archived");
    }
    // A dashboard in another folder stays as it is.
    assert_eq!(
        read_dashboard(&app, &elsewhere["id"])["version"],
        elsewhere["version"]
    );
    let listed: Vec<_> = execute(&app, "list_dashboards", json!({}))
        .unwrap()
        .as_array()
        .unwrap()
        .iter()
        .map(|dashboard| dashboard["id"].clone())
        .collect();
    assert!(!listed.contains(&review["id"]) && listed.contains(&elsewhere["id"]));
    assert_eq!(
        execute(&app, "list_smart_folders", json!({}))
            .unwrap()
            .as_array()
            .unwrap()
            .len(),
        1
    );
    // Nothing new goes inside an archived folder, nor moves there.
    assert!(
        error(
            &app,
            "create_dashboard",
            json!({"folderId": folder["id"], "title": "Late"})
        )
        .contains("active smart folder")
    );
    assert!(
        error(
            &app,
            "update_dashboard",
            json!({"id": elsewhere["id"], "version": elsewhere["version"], "folderId": folder["id"]})
        )
        .contains("active smart folder")
    );
    // A dashboard of an archived folder cannot come back alone.
    let stale = read_dashboard(&app, &review["id"]);
    assert!(
        error(
            &app,
            "update_item_meta",
            json!({"id": review["id"], "version": stale["version"], "meta": {"state": "active"}})
        )
        .contains("active smart folder")
    );
    execute(
        &app,
        "update_item_meta",
        json!({"id": folder["id"], "version": archived["version"], "meta": {"state": "active"}}),
    )
    .unwrap();
    for dashboard in [&overview, &review["id"], &plan["id"], &elsewhere["id"]] {
        assert_eq!(read_dashboard(&app, dashboard)["state"], "active");
    }
    // It opens on its Overview again.
    assert_eq!(
        execute(&app, "list_smart_folders", json!({})).unwrap()[1]["defaultDashboardId"],
        overview
    );
    app.stop_sync().unwrap();
    project.close().unwrap();
}

#[test]
fn writing_goals_count_a_smart_folder_with_its_rules() {
    let (project, app) = started("folder-goals");
    let folder = create_folder(&app, "Drafts");
    let goal = execute(
        &app,
        "create_writing_goal",
        json!({"scope": "folder", "folderId": folder["id"], "startDate": "2026-09-01", "endDate": "2026-10-31", "dailyWordTarget": 500}),
    )
    .unwrap();
    assert_eq!(goal["content"]["scope"], "folder");
    assert_eq!(goal["content"]["folderId"], folder["id"]);
    assert_eq!(goal["content"]["query"], drafts());
    assert!(
        error(
            &app,
            "create_writing_goal",
            json!({"scope": "folder", "folderId": folder["id"], "startDate": "2026-10-01", "endDate": "2026-10-31", "dailyWordTarget": 300})
        )
        .contains("already has a writing goal")
    );
    // All notes goals stay apart from any folder.
    execute(
        &app,
        "create_writing_goal",
        json!({"scope": "all_notes", "startDate": "2026-09-01", "endDate": "2026-10-31", "dailyWordTarget": 500}),
    )
    .unwrap();
    let dashboard = create_dashboard(&app, &folder["id"], "Review");
    assert!(
        execute(
            &app,
            "create_writing_goal",
            json!({"scope": "view", "viewId": dashboard["id"], "startDate": "2026-11-01", "endDate": "2026-11-30", "dailyWordTarget": 500})
        )
        .is_err()
    );
    assert!(
        error(
            &app,
            "create_writing_goal",
            json!({"scope": "folder", "folderId": dashboard["id"], "startDate": "2026-11-01", "endDate": "2026-11-30", "dailyWordTarget": 500})
        )
        .contains("active smart folder")
    );
    app.stop_sync().unwrap();
    project.close().unwrap();
}

#[test]
fn queries_have_no_pins() {
    let (project, app) = started("no-pins");
    let pinned = json!({"version":1,"clauses":[{"polarity":"required","predicate":{"kind":"is","value":"pinned"}}],"sort":[]});
    assert!(execute(&app, "query_items", json!({"query": pinned})).is_err());
    assert!(
        execute(
            &app,
            "validate_query",
            json!({"document": empty(), "pinScopeId": all_notes(&app)["id"]})
        )
        .is_err()
    );
    let capabilities = execute(&app, "read_query_capabilities", json!({})).unwrap();
    assert_eq!(capabilities["states"], json!(["archived"]));
    assert!(execute(&app, "set_note_pin", json!({})).is_err());
    app.stop_sync().unwrap();
    project.close().unwrap();
}

#[test]
fn folders_made_at_once_each_take_a_place_of_their_own() {
    let (_project, app) = started("folder-places");
    // Each place is worked out before the writer, so folders made together
    // read the same last place; the writer rechecks it and the later one
    // takes the next place, so moving one never meets two at one place.
    std::thread::scope(|scope| {
        for index in 0..6 {
            let app = &app;
            scope.spawn(move || create_folder(app, &format!("Folder {index}")));
        }
    });
    let folders = execute(&app, "list_smart_folders", json!({})).unwrap();
    let mut places: Vec<&str> = folders
        .as_array()
        .unwrap()
        .iter()
        .map(|folder| folder["position"].as_str().unwrap())
        .collect();
    assert_eq!(places.len(), 7);
    places.dedup();
    assert_eq!(places.len(), 7);
    let second = &folders[1];
    execute(
        &app,
        "update_smart_folder",
        json!({"id": second["id"], "version": second["version"], "place": {"kind": "after", "id": folders[2]["id"]}}),
    )
    .unwrap();
    // A write that names a place another folder holds is refused.
    let third = &folders[3];
    assert!(
        error(
            &app,
            "update_item",
            json!({"id": third["id"], "version": third["version"], "meta": {}, "content": {
                "query": third["query"], "position": folders[4]["position"]}})
        )
        .contains("changed since it was read")
    );
}
