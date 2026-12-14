// SPDX-License-Identifier: MPL-2.0
// Copyright (c) 2023–2026 BluInk

use crate::structured_query::fixtures::{asc, criteria, desc, field, tag};

use super::support::*;
use axum::body::Body;
use axum::http::{Request, StatusCode};
use serde_json::{Value, json};

#[test]
fn mutations_preserve_canonical_revisions_omitted_fields_and_invalidate_indexed_results() {
    let f = Fixture::new(true);
    let [original, changed] = ["Original", "Changed"].map(|name| f.tag(name));
    // Notes name tags by ID, and only tags that exist.
    assert_eq!(
        f.error(
            "create_item",
            json!({"meta":{"type":"page","title":"Unknown"},"tags":["01a0e2a0-0000-7000-8000-00000000dead"],"content":page_content("")}),
            StatusCode::BAD_REQUEST
        ),
        "Unknown tag."
    );
    let created = f.call("create_item", json!({"meta":{"type":"page","title":"Original"},"tags":[original],"content":page_content("Visible preview text")}));
    let id = &created["id"];
    f.call("query_items", json!({"query":criteria([tag(&original)])}));
    let updated = f.call("update_item", json!({"id":id,"version":created["version"],"meta":{"title":"Changed"},"content":created["content"]}));
    assert_eq!(updated["tags"], json!([original]));
    assert!(
        f.error(
            "update_item",
            json!({"id":id,"version":created["version"],"meta":{},"content":created["content"]}),
            StatusCode::BAD_REQUEST
        )
        .contains("changed since it was read")
    );
    // Tags are edges beside the note: setting them keeps its version.
    let tagged = f.call("set_item_tags", json!({"id":id,"tags":[changed]}));
    assert_eq!(tagged, json!({"id":id,"tags":[changed]}));
    let metadata = f.call(
        "update_item_meta",
        json!({"id":id,"version":updated["version"],"meta":{"title":"Metadata"}}),
    );
    assert_eq!(metadata["content"], json!({}));
    assert_eq!(metadata["tags"], json!([changed]));
    for meta in [
        json!({"title":42}),
        json!({"propertyKeys":5}),
        json!({"summary":[]}),
    ] {
        assert!(
            f.error(
                "update_item_meta",
                json!({"id":id,"version":metadata["version"],"meta":meta}),
                StatusCode::BAD_REQUEST
            )
            .contains("invalid metadata")
        );
    }
    let task = f.call("mutate_note_task", json!({"noteId":id,"version":metadata["version"],"change":{"kind":"create","text":"Review this"}}));
    assert_eq!(task["content"]["text"], "Review this");
    // A task is its own item; the note keeps its revision.
    let read = f.call("read_item", json!({"id":id}));
    assert_eq!(read["version"], metadata["version"]);
    assert!(read.get("pins").is_none());
    assert_eq!(read["meta"]["title"], "Metadata");
    assert_eq!(read["content"], created["content"]);
    assert_eq!(
        f.call("query_items", json!({"query":criteria([tag(&changed)])}))["items"][0]["id"],
        *id
    );
    assert_eq!(
        f.call("query_items", json!({"query":criteria([tag(&original)])}))["count"],
        0
    );
    f.error(
        "update_item_meta",
        json!({"id":id,"version":created["version"],"meta":{"state":"archived"}}),
        StatusCode::BAD_REQUEST,
    );
    assert_eq!(
        f.call(
            "update_item_meta",
            json!({"id":id,"version":read["version"],"meta":{"state":"archived"}})
        )["meta"]["state"],
        "archived"
    );
    assert_eq!(
        f.call("read_item", json!({"id":id}))["meta"]["state"],
        "archived"
    );
}

#[test]
fn public_reads_queries_and_batch_hydration_share_projection_and_validation() {
    let f = Fixture::new(false);
    let research = f.tag("Research");
    let note = f.call("create_item", json!({"meta":{"type":"page","title":"Alpha"},"tags":[research],"content":page_content("Visible preview text")}));
    let id = &note["id"];

    let full = f.call("read_item", json!({"id":id}));
    assert_eq!(full["version"], note["version"]);
    assert_eq!(full["content"], note["content"]);
    assert_eq!(full["tags"], json!([research]));
    assert!(full.get("analytics").is_none());
    assert_eq!(
        f.call("read_item", json!({"id":id,"options":{"content":false}}))["content"],
        json!({})
    );
    let query = f.call(
        "query_items",
        json!({"query":criteria([field("type", "page")]).sorted([asc("title")]),"limit":10}),
    );
    assert_eq!(query["count"], 1);
    assert_eq!(query["items"][0]["id"], *id);
    assert!(
        query["items"][0]["preview"]
            .as_str()
            .unwrap()
            .contains("Visible preview text")
    );
    assert_eq!(
        f.call(
            "query_items",
            json!({"query":criteria([field("type", "page")]).sorted([asc("title")]),"options":{"content":true}})
        )["items"][0]["content"],
        note["content"]
    );
    let batch = f.call(
        "read_items",
        json!({"ids":[uuid::Uuid::now_v7().to_string(),id]}),
    );
    assert_eq!(batch.as_array().unwrap().len(), 1);
    assert_eq!(batch[0]["id"], *id);
    assert_eq!(batch[0]["content"], json!({}));
    let all = f.call("query_items", json!({"query":criteria([])}))["items"].clone();
    assert_eq!(
        all.as_array().unwrap().len(),
        crate::domain::project::item::list_project_item_ids(f.root.path())
            .unwrap()
            .len()
    );
    assert!(all.as_array().unwrap().iter().any(|item| item["id"] == *id));
    for body in [
        json!({}),
        json!({"ids":[id],"query":criteria([])}),
        json!({"ids":vec![id;513]}),
    ] {
        f.error("read_items", body, StatusCode::BAD_REQUEST);
    }
    for (name, body) in [
        (
            "query_items",
            json!({"query":criteria([field("unregistered", "value")])}),
        ),
        ("query_items", json!({"query":criteria([]),"limit":0})),
        ("read_item", json!({"id":uuid::Uuid::now_v7().to_string()})),
    ] {
        f.error(name, body, StatusCode::BAD_REQUEST);
    }
}

#[test]
fn task_queries_keep_collection_membership_page_defaults_scope_and_paging() {
    let f = Fixture::new(true);
    let mut notes = Vec::new();
    let writing = f.tag("Writing");
    for (title, tag) in [
        ("writing", writing.clone()),
        ("research", f.tag("Research")),
    ] {
        let note = f.call(
            "create_item",
            json!({"meta":{"type":"page","title":title},"tags":[tag],"content":page_content("")}),
        );
        f.call(
            "mutate_note_task",
            json!({"noteId":note["id"],"change":{"kind":"create","text":format!("Check {title}")}}),
        );
        notes.push(note);
    }
    assert_eq!(
        f.call(
            "query_note_tasks",
            json!({"query":criteria([field("type", "page"), field("state", "active")]).sorted([desc("modified")]),"status":"open"})
        )["count"],
        2
    );
    let selected = f.call(
        "query_note_tasks",
        json!({"query":criteria([field("type", "page"), field("state", "active"), tag(&writing)]).sorted([desc("modified")]),"status":"open"}),
    );
    assert_eq!(selected["count"], 1);
    assert_eq!(selected["items"][0]["noteId"], notes[0]["id"]);
    let scoped = f.call(
        "query_note_tasks",
        json!({"query":criteria([field("unregistered", "value")]),"noteId":notes[1]["id"],"status":"open"}),
    );
    assert_eq!(scoped["count"], 1);
    assert_eq!(scoped["items"][0]["noteId"], notes[1]["id"]);
    let page = f.call(
        "query_note_tasks",
        json!({"status":"open","limit":1,"offset":1}),
    );
    assert_eq!(page["count"], 2);
    assert_eq!(page["items"].as_array().unwrap().len(), 1);
    assert_eq!(
        f.call("query_note_tasks", json!({"status":"completed"}))["count"],
        0
    );
    for body in [
        json!({"status":"invalid"}),
        json!({"status":"open","limit":0}),
        json!({"status":"open","limit":201}),
        json!({"status":"open","offset":-1}),
        json!({"status":"open","limit":1.5}),
    ] {
        f.error("query_note_tasks", body, StatusCode::BAD_REQUEST);
    }
}

fn pending_completions(f: &Fixture) -> usize {
    crate::domain::test_support::activity_pending(f.root.path())
        .iter()
        .map(|row| row["tasksCompleted"].as_u64().unwrap())
        .sum::<u64>()
        .try_into()
        .unwrap()
}

#[test]
fn page_tasks_read_acknowledged_changes_from_shared_index() {
    let f = Fixture::new(true);
    let note = f.call(
        "create_item",
        json!({"meta":{"type":"page","title":"Task consistency"},"content":page_content("Draft")}),
    );
    let created = f.call("mutate_note_task", json!({"noteId":note["id"],"version":note["version"],"change":{"kind":"create","text":"Read immediately"}}));
    let open = f.call(
        "query_note_tasks",
        json!({"noteId":note["id"],"status":"open"}),
    );
    assert_eq!(open["count"], 1);
    assert_eq!(open["items"][0]["text"], "Read immediately");
    assert_eq!(open["items"][0]["revision"], created["version"]);
    assert_eq!(
        f.call(
            "query_note_tasks",
            json!({"noteId":note["id"],"status":"open","offset":1})
        )["items"],
        json!([])
    );
    let completed = f.call("mutate_note_task", json!({"noteId":note["id"],"version":created["version"],"change":{"kind":"complete","taskId":created["id"],"revision":created["version"]}}));
    assert_eq!(
        f.call(
            "query_note_tasks",
            json!({"noteId":note["id"],"status":"open"})
        )["count"],
        0
    );
    assert_eq!(
        f.call(
            "query_note_tasks",
            json!({"noteId":note["id"],"status":"completed"})
        )["items"][0]["revision"],
        completed["version"]
    );
    f.error(
        "query_note_tasks",
        json!({"noteId":"../outside","status":"open"}),
        StatusCode::BAD_REQUEST,
    );
}

#[test]
fn task_reopen_records_each_completion_and_text_edits_do_not_create_writing_activity() {
    let f = Fixture::new(false);
    let note = f.call("create_item",json!({"meta":{"type":"page","title":"Draft","due_date":"2026-10-01"},"content":page_content("")}));
    let created = f.call(
        "mutate_note_task",
        json!({"noteId":note["id"],"change":{"kind":"create","text":"Revise"}}),
    );
    let task = &created["id"];
    let edited = f.call("mutate_note_task",json!({"noteId":note["id"],"change":{"kind":"edit","taskId":task,"revision":created["version"],"text":"Revise outline"}}));
    assert_eq!(edited["content"]["text"], "Revise outline");
    assert_eq!(edited["meta"]["due_date"], "2026-10-01");
    let changed_note = f.call(
        "update_item_meta",
        json!({"id":note["id"],"version":note["version"],"meta":{"due_date":"2026-11-01"}}),
    );
    assert_eq!(
        f.call("read_item", json!({"id":task}))["meta"]["due_date"],
        "2026-10-01"
    );
    assert_eq!(pending_completions(&f), 0);
    let completed = f.call("mutate_note_task",json!({"noteId":note["id"],"change":{"kind":"complete","taskId":task,"revision":edited["version"]}}));
    assert!(completed["content"]["completedAt"].is_string());
    f.error("mutate_note_task",json!({"noteId":note["id"],"change":{"kind":"reopen","taskId":task,"revision":edited["version"]}}),StatusCode::BAD_REQUEST);
    let reopened = f.call("mutate_note_task",json!({"noteId":note["id"],"change":{"kind":"reopen","taskId":task,"revision":completed["version"]}}));
    assert!(reopened["content"].get("completedAt").is_none());
    let second = f.call("mutate_note_task",json!({"noteId":note["id"],"change":{"kind":"complete","taskId":task,"revision":reopened["version"]}}));
    assert!(second["content"]["completedAt"].is_string());
    assert_eq!(
        f.call("read_item", json!({"id":note["id"]}))["version"],
        changed_note["version"]
    );
    assert_eq!(pending_completions(&f), 2);
}

#[test]
fn a_task_note_and_checklist_save_with_an_edit_and_come_back_in_task_lists() {
    let f = Fixture::new(false);
    let note = f.call(
        "create_item",
        json!({"meta":{"type":"page","title":"Draft"},"content":page_content("")}),
    );
    let created = f.call(
        "mutate_note_task",
        json!({"noteId":note["id"],"change":{"kind":"create","text":"Send the draft"}}),
    );
    let edited = f.call("mutate_note_task",json!({"noteId":note["id"],"change":{"kind":"edit","taskId":created["id"],"revision":created["version"],
        "text":"Send the draft","notes":"Middle chapters only.","checklist":[{"id":"a","text":"Export","done":true}]}}));
    let listed = &f.call(
        "query_note_tasks",
        json!({"noteId":note["id"],"status":"open"}),
    )["items"][0];
    assert_eq!(listed["notes"], "Middle chapters only.");
    assert_eq!(
        listed["checklist"],
        json!([{"id":"a","text":"Export","done":true}])
    );
    f.error("mutate_note_task",json!({"noteId":note["id"],"change":{"kind":"edit","taskId":created["id"],"revision":edited["version"],
        "text":"Send","checklist":[{"id":"a","text":"Export"}]}}),StatusCode::BAD_REQUEST);
    // Without them, a task lists neither.
    let plain = f.call(
        "mutate_note_task",
        json!({"noteId":note["id"],"change":{"kind":"create","text":"Plain"}}),
    );
    let tasks = f.call(
        "query_note_tasks",
        json!({"noteId":note["id"],"status":"open"}),
    );
    let row = tasks["items"]
        .as_array()
        .unwrap()
        .iter()
        .find(|task| task["taskId"] == plain["id"])
        .unwrap();
    assert!(row.get("notes").is_none() && row.get("checklist").is_none());
}

#[test]
fn goals_preserve_scopes_dates_and_atomic_reservations() {
    let f = Fixture::new(true);
    let body = json!({"scope":"all_notes","startDate":"2026-09-01","endDate":"2026-10-31","dailyWordTarget":500});
    let first = f.call("create_writing_goal", body.clone());
    assert_eq!(first["meta"]["type"], "goal");
    assert_eq!(first["content"]["dailyWordTarget"], 500);
    assert!(f.error("create_writing_goal", json!({"scope":"all_notes","startDate":"2026-10-01","endDate":"2026-11-30","dailyWordTarget":250}), StatusCode::BAD_REQUEST).contains("already has a writing goal"));
    let later = f.call("create_writing_goal", json!({"scope":"all_notes","startDate":"2026-11-01","endDate":"2026-12-31","dailyWordTarget":300}));
    assert_ne!(later["id"], first["id"]);
    let novel = f.tag("Novel");
    let folder = f.call("create_smart_folder", json!({"title":"Novel chapters","query":criteria([tag(&novel)]).sorted([desc("modified")])}))["folder"].clone();
    let scoped = f.call("create_writing_goal", json!({"scope":"folder","folderId":folder["id"],"startDate":"2026-09-01","endDate":"2026-10-31","dailyWordTarget":500}));
    assert_eq!(scoped["content"]["folderId"], folder["id"]);
    assert_eq!(
        scoped["content"]["query"],
        json!(criteria([tag(&novel)]).sorted([desc("modified")]))
    );
    let concurrent = Fixture::new(false);
    let request = || {
        Request::builder()
            .method("POST")
            .uri("/api/create_writing_goal")
            .body(Body::from(body.to_string()))
            .unwrap()
    };
    let (a, b) = concurrent.runtime.block_on(futures_util::future::join(
        concurrent.send_async(request()),
        concurrent.send_async(request()),
    ));
    let mut statuses = [a.0, b.0];
    statuses.sort();
    assert_eq!(statuses, [StatusCode::OK, StatusCode::BAD_REQUEST]);
}

#[test]
fn concurrent_note_save_and_task_mutation_have_independent_revisions() {
    let f = Fixture::new(false);
    let note = f.call(
        "create_item",
        json!({"meta":{"type":"page","title":"Draft"},"content":page_content("")}),
    );
    let task = f.call(
        "mutate_note_task",
        json!({"noteId":note["id"],"change":{"kind":"create","text":"Revise"}}),
    );
    let request = |name: &str, body: Value| {
        Request::builder()
            .method("POST")
            .uri(format!("/api/{name}"))
            .body(Body::from(body.to_string()))
            .unwrap()
    };
    let a = request(
        "update_item",
        json!({"id":note["id"],"version":note["version"],"meta":{"title":"Updated"},"content":note["content"]}),
    );
    let b = request(
        "mutate_note_task",
        json!({"noteId":note["id"],"version":note["version"],"change":{"kind":"complete","taskId":task["id"],"revision":task["version"]}}),
    );
    let (a, b) = f
        .runtime
        .block_on(futures_util::future::join(f.send_async(a), f.send_async(b)));
    let mut statuses = [a.0, b.0];
    statuses.sort();
    assert_eq!(statuses, [StatusCode::OK, StatusCode::OK]);
}
