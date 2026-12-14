// SPDX-License-Identifier: MPL-2.0
// Copyright (c) 2023–2026 BluInk

use crate::domain::project::folders::notes_query;
use crate::domain::project::query::QueryDocument;
use crate::structured_query::fixtures::{asc, criteria, field, tag};

use super::support::{Fixture, page_content};
use axum::http::StatusCode;
use serde_json::{Value, json};

/// The query a folder's notes match, as the browser composes it.
fn folder_notes(folder: &Value) -> Value {
    let rules: QueryDocument = serde_json::from_value(folder["query"].clone()).unwrap();
    serde_json::to_value(notes_query(&rules).unwrap()).unwrap()
}

#[test]
#[expect(
    clippy::too_many_lines,
    reason = "One folder goes through each operation in order, so each step's state stays visible."
)]
fn smart_folders_and_the_dashboards_inside_them_round_trip_over_http() {
    let f = Fixture::new(false);
    let context = f.call("read_project_context", json!({}));
    let folders = f.call("list_smart_folders", json!({}));
    assert_eq!(folders[0]["id"], context["allNotesId"]);
    assert!(folders[0].get("layout").is_none());
    let today = f.call("list_dashboards", json!({}))[0].clone();
    let writing = f.call("list_dashboards", json!({}))[1].clone();
    assert_eq!(writing["title"], "Writing");
    assert_eq!(folders[0]["defaultDashboardId"], today["id"]);
    assert_eq!(
        context["startPage"],
        json!({"kind": "dashboard", "id": today["id"]})
    );
    assert_eq!(today["folderId"], folders[0]["id"]);
    let label = f.call("create_tag", json!({"name": "draft"}));
    let made = f.call(
        "create_smart_folder",
        json!({"title": "Drafts", "query": criteria([tag(label["id"].as_str().unwrap())]), "calendarField": "meta.due_date"}),
    );
    let (folder, overview) = (made["folder"].clone(), made["dashboard"].clone());
    assert_eq!(folder["calendarField"], "meta.due_date");
    assert_eq!(overview["title"], "Overview");
    assert_eq!(overview["folderId"], folder["id"]);
    assert_eq!(folder["defaultDashboardId"], overview["id"]);
    assert_eq!(
        f.call("read_dashboard", json!({"id": overview["id"]})),
        overview
    );
    f.error(
        "create_smart_folder",
        json!({"title": "Odd", "query": criteria([]), "layout": {"kind": "list"}}),
        StatusCode::BAD_REQUEST,
    );
    f.error("create_view", json!({}), StatusCode::NOT_FOUND);
    let desk = f.call(
        "create_dashboard",
        json!({"folderId": folder["id"], "title": "Desk", "widgets": [
            {"id": "00000000-0000-7000-8000-000000000611", "config": {"kind": "view", "tabs": [
                {"id": "00000000-0000-7000-8000-000000000612", "title": "Due", "kind": "calendar", "field": "meta.due_date"}
            ]}}
        ]}),
    );
    assert_eq!(desk["folderId"], folder["id"]);
    assert_eq!(f.call("read_dashboard", json!({"id": desk["id"]})), desk);
    let context = f.call(
        "set_start_page",
        json!({"page": {"kind": "folder", "id": folder["id"]}}),
    );
    assert_eq!(
        context["startPage"],
        json!({"kind": "folder", "id": folder["id"]})
    );
    // A folder opens only on an active dashboard inside it.
    f.error(
        "update_smart_folder",
        json!({"id": folder["id"], "version": folder["version"], "defaultDashboardId": today["id"]}),
        StatusCode::BAD_REQUEST,
    );
    let moved = f.call(
        "update_smart_folder",
        json!({"id": folder["id"], "version": folder["version"], "place": {"kind": "first"}, "defaultDashboardId": desk["id"]}),
    );
    assert_eq!(moved["defaultDashboardId"], desk["id"]);
    assert_eq!(
        f.call("list_smart_folders", json!({}))[0]["id"],
        moved["id"]
    );
    f.call(
        "archive_smart_folder",
        json!({"id": folder["id"], "version": moved["version"]}),
    );
    // Archiving the folder archives the dashboards inside it, and the start
    // page falls back to All notes' first dashboard.
    let archived = f.call("read_dashboard", json!({"id": desk["id"]}));
    assert_eq!(archived["state"], "archived");
    assert_eq!(archived["widgets"], desk["widgets"]);
    assert_eq!(
        f.call("read_dashboard", json!({"id": overview["id"]}))["state"],
        "archived"
    );
    let context = f.call("read_project_context", json!({}));
    assert_eq!(
        context["startPage"],
        json!({"kind": "dashboard", "id": today["id"]})
    );
    // Any dashboard can go, the last too; then All notes opens.
    f.call(
        "archive_dashboard",
        json!({"id": today["id"], "version": today["version"]}),
    );
    let context = f.call("read_project_context", json!({}));
    assert_eq!(
        context["startPage"],
        json!({"kind": "dashboard", "id": writing["id"]})
    );
    assert_eq!(
        f.call("list_smart_folders", json!({}))[0]["defaultDashboardId"],
        writing["id"]
    );
    f.call(
        "archive_dashboard",
        json!({"id": writing["id"], "version": writing["version"]}),
    );
    let context = f.call("read_project_context", json!({}));
    assert_eq!(
        context["startPage"],
        json!({"kind": "folder", "id": folders[0]["id"]})
    );
}

#[test]
fn folder_rules_scope_tasks_activity_day_details_and_label_passages() {
    let f = Fixture::new(false);
    let date = f.call("read_dashboard_analytics", json!({}))["days"]
        .as_array()
        .unwrap()
        .last()
        .unwrap()["date"]
        .clone();
    let mut notes = Vec::new();
    let mut folders = Vec::new();
    for (name, text) in [("first", "one two"), ("second", "three four five")] {
        let label = f.call("create_tag", json!({"name": name}));
        let mut content = page_content(text);
        content["document"]["content"][0]["attrs"] = json!({"labels":["source"]});
        let note = f.call(
            "create_item",
            json!({"meta":{"type":"page","title":text},"tags":[label["id"]],"content":content}),
        );
        f.call("mutate_note_task", json!({"noteId":note["id"],"version":note["version"],"change":{"kind":"create","text":text}}));
        notes.push(note);
        folders.push(
            f.call(
                "create_smart_folder",
                json!({"title": name, "query": criteria([tag(label["id"].as_str().unwrap())])}),
            )["folder"]
                .clone(),
        );
    }
    for (index, folder) in folders.iter().enumerate() {
        let query = folder_notes(folder);
        let tasks = f.call("query_note_tasks", json!({"query":query,"status":"open"}));
        assert_eq!(tasks["count"], 1);
        assert_eq!(tasks["items"][0]["noteId"], notes[index]["id"]);
        let activity = f.call(
            "read_dashboard_analytics",
            json!({"query":query,"startDate":date,"endDate":date}),
        );
        assert_eq!(activity["summary"]["wordsAdded"], index + 2);
        let details = f.call(
            "read_dashboard_day_details",
            json!({"query":query,"date":date}),
        );
        assert_eq!(details["items"].as_array().unwrap().len(), 1);
        assert_eq!(details["items"][0]["id"], notes[index]["id"]);
        let passages = f.call(
            "query_label_passages",
            json!({"label":"source","query":query,"limit":1,"offset":0}),
        );
        assert_eq!(passages["count"], 1);
        assert_eq!(passages["items"][0]["itemId"], notes[index]["id"]);
    }
    let all_passages = f.call(
        "query_label_passages",
        json!({"label":"source","limit":1,"offset":1}),
    );
    assert_eq!(all_passages["count"], 2);
    assert_eq!(all_passages["items"].as_array().unwrap().len(), 1);
    // Reads no longer take a pin scope.
    f.error(
        "validate_query",
        json!({"document": criteria([]), "pinScopeId": folders[0]["id"]}),
        StatusCode::BAD_REQUEST,
    );
}

#[test]
fn tag_counts_can_be_scoped_to_any_folders_rules() {
    let f = Fixture::new(false);
    let [people, actor, film, director] = ["people", "actor", "film", "director"]
        .map(|name| f.call("create_tag", json!({"name": name}))["id"].clone());
    for (title, tags, status) in [
        ("Ana", json!([people, actor]), "draft"),
        ("Ben", json!([people, actor, director]), "final"),
        ("Cy", json!([people, director]), "draft"),
        ("Reel", json!([film]), "draft"),
    ] {
        f.call(
            "create_item",
            json!({"meta": {"type": "page", "title": title, "status": status}, "tags": tags, "content": page_content(title)}),
        );
    }
    let archived = f.call(
        "create_item",
        json!({"meta": {"type": "page", "title": "Old"}, "tags": [people, actor], "content": page_content("Old")}),
    );
    f.call(
        "update_item_meta",
        json!({"id": archived["id"], "version": archived["version"], "meta": {"state": "archived"}}),
    );
    let counts = |request: Value| -> Vec<(String, u64)> {
        f.call("read_facet_counts", request)
            .as_array()
            .unwrap()
            .iter()
            .map(|count| {
                (
                    count["key"].as_str().unwrap().to_owned(),
                    count["count"].as_u64().unwrap(),
                )
            })
            .collect()
    };
    let key = |id: &Value| id.as_str().unwrap().to_owned();
    let sorted = |mut pairs: Vec<(String, u64)>| {
        pairs.sort();
        pairs
    };
    // A folder of a tag: the tags on its active notes.
    let in_people = json!({"kind": "tag", "query": criteria([tag(people.as_str().unwrap())])});
    assert_eq!(
        sorted(counts(in_people.clone())),
        sorted(vec![
            (key(&people), 3),
            (key(&actor), 2),
            (key(&director), 2)
        ])
    );
    // A folder of any rules, such as a status.
    let drafts = json!({"kind": "tag", "query": criteria([field("status", "draft")])});
    assert_eq!(
        sorted(counts(drafts)),
        sorted(vec![
            (key(&people), 2),
            (key(&actor), 1),
            (key(&director), 1),
            (key(&film), 1)
        ])
    );
    // Within a folder, narrowed by the chosen tags too.
    let mut narrowed = in_people;
    narrowed["keys"] = json!([actor]);
    narrowed["sourceType"] = json!("page");
    assert_eq!(
        sorted(counts(narrowed)),
        sorted(vec![(key(&people), 2), (key(&director), 1)])
    );
    // All notes' empty rules count every active note, from the cached counts,
    // with or without chosen tags.
    assert_eq!(
        sorted(counts(json!({"kind": "tag", "query": criteria([])}))),
        sorted(counts(json!({"kind": "tag", "sourceType": "page"})))
    );
    assert_eq!(
        sorted(counts(
            json!({"kind": "tag", "query": criteria([]), "keys": [actor]})
        )),
        sorted(counts(
            json!({"kind": "tag", "sourceType": "page", "keys": [actor]})
        ))
    );
    // Rules never widen counts beyond pages.
    assert_eq!(
        counts(json!({"kind": "tag", "query": criteria([]), "sourceType": "snippet"})),
        Vec::new()
    );
    // The query is checked in Rust like any other.
    f.error(
        "read_facet_counts",
        json!({"kind": "tag", "query": criteria([field("nowhere", "x")])}),
        StatusCode::BAD_REQUEST,
    );
    f.error(
        "read_facet_counts",
        json!({"kind": "tag", "query": "#people"}),
        StatusCode::BAD_REQUEST,
    );
}

#[test]
fn field_counts_say_which_properties_a_folders_notes_use() {
    let f = Fixture::new(false);
    let people = f.call("create_tag", json!({"name": "people"}))["id"].clone();
    f.call(
        "create_property",
        json!({"key": "role", "valueType": "select", "options": ["lead", "extra"]}),
    );
    for (title, meta) in [
        ("Ana", json!({"role": "lead", "status": "draft"})),
        ("Ben", json!({"role": "extra"})),
        ("Cy", json!({})),
    ] {
        let mut meta = meta;
        meta["type"] = json!("page");
        meta["title"] = json!(title);
        f.call(
            "create_item",
            json!({"meta": meta, "tags": [people], "content": page_content(title)}),
        );
    }
    f.call(
        "create_item",
        json!({"meta": {"type": "page", "title": "Elsewhere", "status": "final"}, "content": page_content("Elsewhere")}),
    );
    let counts = |request: Value| -> Vec<(String, u64)> {
        let mut pairs: Vec<_> = f
            .call("read_facet_counts", request)
            .as_array()
            .unwrap()
            .iter()
            .map(|count| {
                (
                    count["key"].as_str().unwrap().to_owned(),
                    count["count"].as_u64().unwrap(),
                )
            })
            .filter(|(key, _)| key == "role" || key == "status")
            .collect();
        pairs.sort();
        pairs
    };
    // In the folder of people, two notes have a role and one a status.
    assert_eq!(
        counts(json!({"kind": "field", "query": criteria([tag(people.as_str().unwrap())])})),
        vec![("role".to_owned(), 2), ("status".to_owned(), 1)]
    );
    // Every note counts without rules.
    assert_eq!(
        counts(json!({"kind": "field", "query": criteria([])})),
        vec![("role".to_owned(), 2), ("status".to_owned(), 2)]
    );
    // Fields are counted, never chosen.
    f.error(
        "read_facet_counts",
        json!({"kind": "field", "keys": ["role"]}),
        StatusCode::BAD_REQUEST,
    );
}

#[test]
fn note_candidates_are_bounded_and_need_a_valid_query() {
    let f = Fixture::new(false);
    let all = criteria([field("type", "page"), field("state", "active")]);
    assert_eq!(
        f.call("resolve_notes", json!({"query": all, "ids": []})),
        json!([])
    );
    let valid_id = "00000000-0000-7000-8000-000000000501";
    for extra in [
        json!({"ids":vec![valid_id; 51]}),
        json!({"ids":["../invalid"]}),
        json!({"ids":[],"limit":0}),
        json!({"ids":[],"limit":51}),
        json!({"ids":[],"workspaceId":valid_id}),
    ] {
        let mut request = extra;
        request["query"] = json!(all);
        f.error("resolve_notes", request, StatusCode::BAD_REQUEST);
    }
    f.error(
        "resolve_notes",
        json!({"query": {}, "ids": []}),
        StatusCode::BAD_REQUEST,
    );
}

#[test]
fn note_resolution_preserves_candidate_order_and_native_membership() {
    let mut f = Fixture::new(false);
    f.call(
        "create_property",
        json!({"key":"author","valueType":"text"}),
    );
    let query = criteria([
        field("type", "page"),
        field("state", "active"),
        field("author", "Mary"),
    ])
    .sorted([asc("title")]);
    let first = f.call("create_item", json!({"meta":{"type":"page","title":"Alpha","author":"Mary"},"content":page_content("First candidate")}));
    let second = f.call("create_item", json!({"meta":{"type":"page","title":"Beta","author":"Mary"},"content":page_content("Second candidate")}));
    let outside = f.call("create_item", json!({"meta":{"type":"page","title":"Outside","author":"John"},"content":page_content("Outside criteria")}));
    let archived = f.call("create_item", json!({"meta":{"type":"page","state":"archived","title":"Archived","author":"Mary"},"content":page_content("Archived candidate")}));
    let candidates = json!([
        "00000000-0000-7000-8000-000000000501",
        "00000000-0000-7000-8000-000000000502",
        outside["id"],
        second["id"],
        first["id"],
        second["id"],
        archived["id"],
    ]);
    let found = f.call("resolve_notes", json!({"query":query,"ids":candidates}));
    let ids = |items: &Value| {
        items
            .as_array()
            .unwrap()
            .iter()
            .map(|item| item["id"].clone())
            .collect::<Vec<_>>()
    };
    assert_eq!(ids(&found), vec![second["id"].clone(), first["id"].clone()]);
    assert!(
        found
            .as_array()
            .unwrap()
            .iter()
            .all(|item| item["content"] == json!({}))
    );
    assert_eq!(f.call("read_item", json!({"id":first["id"]})), first);
    assert_eq!(
        ids(&f.call(
            "resolve_notes",
            json!({"query":query,"ids":candidates,"limit":1})
        )),
        vec![second["id"].clone()]
    );
    f.call(
        "update_item_meta",
        json!({"id":first["id"],"version":first["version"],"meta":{"author":"John"}}),
    );
    assert_eq!(
        ids(&f.call("resolve_notes", json!({"query":query,"ids":candidates}))),
        vec![second["id"].clone()]
    );
    f.call(
        "update_item_meta",
        json!({"id":second["id"],"version":second["version"],"meta":{"state":"archived"}}),
    );
    f.reopen(true);
    assert_eq!(
        f.call("resolve_notes", json!({"query":query,"ids":candidates})),
        json!([])
    );
}
