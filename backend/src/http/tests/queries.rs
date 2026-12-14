// SPDX-License-Identifier: MPL-2.0
// Copyright (c) 2023–2026 BluInk

use crate::structured_query::fixtures::{asc, criteria, desc, field, term};

use super::support::*;
use axum::http::StatusCode;
use jiff::Timestamp;
use serde_json::{Value, json};

#[test]
fn query_previews_and_calendar_are_visible_after_commit_and_reopen() {
    let mut f = Fixture::new(false);
    let item=f.call("create_item",json!({"meta":{"type":"page","title":"Native search"},"content":{"document": {"type":"doc","content":[{"type":"paragraph","content":[{"type":"text","text":"A searchable portable document"}]},{"type":"image","attrs":{"src":"/assets/cover.jpg"}}]}}}));
    let initial = f.call(
        "query_items",
        json!({"query":criteria([term("searchable")])}),
    );
    assert_eq!(initial["count"], 1);
    assert_eq!(initial["items"][0]["id"], item["id"]);
    assert_eq!(
        initial["items"][0]["preview"],
        "A searchable portable document"
    );
    assert_eq!(initial["items"][0]["previewImage"], "/assets/cover.jpg");
    let date = &item["createdAt"].as_str().unwrap()[..10];
    assert_eq!(f.call("read_calendar_buckets",json!({"query":crate::structured_query::document::QueryDocument::active_pages(),"field":"created","startDate":date,"endDate":date,"granularity":"day"})),json!({"buckets":[{"date":date,"count":1}]}));
    f.call("update_item",json!({"id":item["id"],"version":item["version"],"meta":item["meta"],"content":page_content("Externally changed content")}));
    assert_eq!(
        f.call(
            "query_items",
            json!({"query":criteria([term("externally")])})
        )["items"][0]["id"],
        item["id"]
    );
    f.reopen(true);
    assert_eq!(
        f.call(
            "query_items",
            json!({"query":criteria([term("externally")])})
        )["items"][0]["id"],
        item["id"]
    );
}

#[test]
fn task_index_keeps_page_owned_tasks_when_prose_is_replaced() {
    let f = Fixture::new(false);
    let note = f.page("Task host", "Draft");
    let review = f.call(
        "mutate_note_task",
        json!({"noteId":note["id"],"change":{"kind":"create","text":"Review"}}),
    );
    let source = f.call(
        "mutate_note_task",
        json!({"noteId":note["id"],"change":{"kind":"create","text":"Find source"}}),
    );
    let open = review["id"].as_str().unwrap();
    let orphan = source["id"].as_str().unwrap();
    let initial = f.call(
        "query_note_tasks",
        json!({"query":criteria([field("type", "page")]),"status":"open","limit":1,"offset":0}),
    );
    assert_eq!(initial["count"], 2);
    assert_eq!(initial["items"].as_array().unwrap().len(), 1);
    assert_eq!(initial["items"][0]["noteTitle"], "Task host");
    f.page("Unrelated one", "No tasks");
    f.page("Unrelated two", "No tasks");
    let broad = f.call(
        "query_note_tasks",
        json!({"query":criteria([field("type", "page")]),"status":"open"}),
    );
    assert_eq!(broad["count"], 2);
    assert!(
        broad["items"]
            .as_array()
            .unwrap()
            .iter()
            .all(|task| task["noteTitle"] == "Task host")
    );
    let all = f.call(
        "query_note_tasks",
        json!({"noteId":note["id"],"status":"open"}),
    );
    let mut tasks = all["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|task| {
            (
                task["taskId"].as_str().unwrap(),
                task["noteId"].as_str().unwrap(),
                task["text"].as_str().unwrap(),
            )
        })
        .collect::<Vec<_>>();
    tasks.sort_unstable();
    let mut expected = vec![
        (open, note["id"].as_str().unwrap(), "Review"),
        (orphan, note["id"].as_str().unwrap(), "Find source"),
    ];
    expected.sort_unstable();
    assert_eq!(tasks, expected);
    assert_eq!(
        f.call(
            "query_note_tasks",
            json!({"query":criteria([field("tag", "01a0e2a0-0000-7000-8000-00000000dead")]),"status":"open"})
        )["count"],
        0
    );
    f.call("update_item",json!({"id":note["id"],"version":note["version"],"meta":note["meta"],"content":page_content("Replaced all prose")}));
    f.call("mutate_note_task",json!({"noteId":note["id"],"change":{"kind":"complete","taskId":open,"revision":review["version"]}}));
    f.call("mutate_note_task",json!({"noteId":note["id"],"change":{"kind":"delete","taskId":orphan,"revision":source["version"]}}));
    assert_eq!(
        f.call(
            "query_note_tasks",
            json!({"noteId":note["id"],"status":"completed"})
        )["items"][0]["taskId"],
        open
    );
    assert_eq!(
        f.call(
            "query_note_tasks",
            json!({"noteId":note["id"],"status":"open"})
        )["count"],
        0
    );
}

#[test]
#[expect(
    clippy::too_many_lines,
    reason = "Keep each end-to-end scenario together so setup, failure checks and cleanup remain visible."
)]
fn named_facets_and_custom_properties_preserve_inference_counts_and_query_analysis() {
    let f = Fixture::new(false);
    f.call(
        "create_property",
        json!({"key":"author","valueType":"text"}),
    );
    let target = f.page("Target", "Target");
    let methods = f.tag("Research methods");
    let other = f.tag("Other");
    let source=f.call("create_item",json!({"meta":{"type":"page","title":"Source","author":"Roberto Bolaño"},"tags":[methods, other],"content":{"document": {"type":"doc","content":[{"type":"paragraph","content":[{"type":"text","text":"Tagged source","marks":[{"type":"link","attrs":{"href":format!("/?note={}",target["id"].as_str().unwrap())}}]}]}]}}}));
    // Tag counts are keyed by tag ID, and chosen tags are IDs too.
    assert_eq!(
        f.call(
            "read_facet_counts",
            json!({"kind":"tag","keys":[],"sourceType":"page"})
        ),
        json!([{"key":other,"count":1},{"key":methods,"count":1}])
    );
    assert_eq!(
        f.call(
            "read_facet_counts",
            json!({"kind":"tag","keys":[methods],"sourceType":"page"})
        ),
        json!([{"key":other,"count":1}])
    );
    // Tags list by name.
    let tags = json!([
        {"id":other,"name":"Other","usageCount":1,"inferred":false},
        {"id":methods,"name":"Research methods","usageCount":1,"inferred":false}
    ]);
    assert_eq!(f.call("list_tags", json!({})), tags);
    let unused = f.tag("Unused");
    assert_eq!(
        f.call("list_tags", json!({})),
        json!([tags[0], tags[1], {"id":unused,"name":"Unused","usageCount":0,"inferred":false}])
    );
    f.call("remove_tag", json!({"id":unused}));
    assert_eq!(f.call("list_tags", json!({})), tags);
    f.call("create_facet", json!({"key":"review"}));
    assert_eq!(f.call("list_tags", json!({})), tags);
    assert_eq!(
        f.call("list_facets", json!({})),
        json!([{"key":"review","usageCount":0,"inferred":false}])
    );
    f.call("relabel_paragraphs", json!({"from":"review"}));
    assert_eq!(f.call("list_facets", json!({})), json!([]));
    let fields = f.call("read_metadata_fields", json!({}));
    assert!(fields[1]["revision"].is_string());
    assert_eq!(
        &fields.as_array().unwrap()[..2],
        &[
            json!({"key":"summary","valueType":"text","source":"builtin"}),
            json!({"key":"author","valueType":"text","source":"registered","revision":fields[1]["revision"]})
        ]
    );
    assert!(
        fields
            .as_array()
            .unwrap()
            .iter()
            .any(|field| field["key"] == "status" && field["system"] == true)
    );
    for query in [
        criteria([field("tag", &methods)]),
        criteria([field("author", "Roberto Bolaño")]),
        criteria([field("tag", &methods)]).sorted([desc("modified")]),
    ] {
        let result = f.call("query_items", json!({"query":query}));
        assert_eq!(result["items"].as_array().unwrap().len(), 1);
        assert_eq!(result["items"][0]["id"], source["id"]);
    }
    assert_eq!(
        f.call(
            "query_items",
            json!({"query":criteria([field("tag", "01a0e2a0-0000-7000-8000-00000000dead")])})
        )["items"],
        json!([])
    );
    let mut ids = f.call(
        "query_items",
        json!({"query":criteria([field("type", "page")])}),
    )["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|item| item["id"].as_str().unwrap().to_owned())
        .collect::<Vec<_>>();
    ids.sort();
    let mut expected = vec![
        source["id"].as_str().unwrap().to_owned(),
        target["id"].as_str().unwrap().to_owned(),
    ];
    expected.sort();
    assert_eq!(ids, expected);
    assert_eq!(
        f.call(
            "validate_query",
            json!({"document":criteria([field("author", "Roberto Bolaño")])})
        )["valid"],
        true
    );
    let invalid = f.call(
        "validate_query",
        json!({"document":criteria([field("unknown_property", "value")])}),
    );
    assert!(!invalid["valid"].as_bool().unwrap());
    assert!(
        invalid["diagnostics"][0]["message"]
            .as_str()
            .unwrap()
            .contains("Unknown query field")
    );
}

#[test]
fn string_and_numeric_fast_fields_keep_sort_precedence_missing_values_and_paging() {
    let f = Fixture::new(false);
    f.call(
        "create_property",
        json!({"key":"genre","valueType":"select","options":["biography","science_fiction"]}),
    );
    f.call(
        "create_property",
        json!({"key":"rating","valueType":"number"}),
    );
    let beta=f.call("create_item",json!({"meta":{"type":"page","title":"Beta","genre":"science_fiction","rating":2.5},"content":page_content("Beta")}));
    let alpha=f.call("create_item",json!({"meta":{"type":"page","title":"Alpha","genre":"biography","rating":4.5},"content":page_content("Alpha")}));
    let missing=f.call("create_item",json!({"meta":{"type":"page","title":"Missing","rating":3.5},"content":page_content("Missing")}));
    for query in [
        criteria([field("type", "page")]).sorted([asc("genre")]),
        criteria([field("type", "page")]).sorted([asc("title")]),
    ] {
        assert_eq!(
            ids(&f.call("query_items", json!({"query":query,"limit":3}))),
            json!([alpha["id"], beta["id"], missing["id"]])
        );
    }
    let page = f.call(
        "query_items",
        json!({"query":criteria([field("type", "page")]).sorted([desc("rating")]),"limit":1,"offset":1}),
    );
    assert_eq!(ids(&page), json!([missing["id"]]));
    assert_eq!(page["count"], 3);
}

fn ids(result: &Value) -> Value {
    Value::Array(
        result["items"]
            .as_array()
            .unwrap()
            .iter()
            .map(|hit| hit["id"].clone())
            .collect(),
    )
}

#[test]
fn query_paging_is_bounded_and_calendar_rejects_impossible_dates() {
    let f = Fixture::new(false);
    f.call(
        "create_item",
        json!({"meta":{"type":"page","title":"Page"},"content":page_content("One")}),
    );
    let query = crate::structured_query::document::QueryDocument::active_pages();
    for limit in [0, 10_001, u32::MAX] {
        f.error(
            "query_items",
            json!({"query":query,"limit":limit}),
            StatusCode::BAD_REQUEST,
        );
    }
    let result = f.call(
        "query_items",
        json!({"query":query,"limit":10,"offset":u32::MAX}),
    );
    assert_eq!(result["count"], 1);
    assert_eq!(result["items"], json!([]));
    for date in ["2026-02-30", "2026-13-01", "2025-02-29"] {
        f.error("read_calendar_buckets", json!({"query":query,"field":"created","startDate":date,"endDate":date,"granularity":"day"}), StatusCode::BAD_REQUEST);
    }
}

#[test]
fn committed_activity_survives_reopen_and_counts_task_completion_once() {
    let mut f = Fixture::new(false);
    let note = f.page("Activity note", "one two");
    let edited=f.call("update_item",json!({"id":note["id"],"version":note["version"],"meta":note["meta"],"content":page_content("one two three four")}));
    let now = Timestamp::now();
    let day = crate::time::utc_date(now).to_string();
    let task = f.call(
        "mutate_note_task",
        json!({"noteId":note["id"],"change":{"kind":"create","text":"A daily goal"}}),
    );
    let completed = f.call("mutate_note_task",json!({"noteId":note["id"],"change":{"kind":"complete","taskId":task["id"],"revision":task["version"]}}));
    assert_eq!(
        f.call("read_item", json!({"id":note["id"]}))["version"],
        edited["version"]
    );
    let bounds = json!({"startDate":day,"endDate":day});
    let recovered = f.call("read_dashboard_analytics", bounds.clone());
    f.reopen(true);
    let response = f.call("read_dashboard_analytics", bounds);
    assert_eq!(response, recovered);
    for (key, value) in [
        ("wordsAdded", 4),
        ("wordsDeleted", 0),
        ("netWordChange", 4),
        ("tasksCompleted", 1),
    ] {
        assert_eq!(response["days"][0][key], value);
    }
    assert_eq!(response["summary"]["currentStreak"], 1);
    assert_eq!(response["summary"]["activeDays"], 1);
    let details = f.call("read_dashboard_day_details", json!({"date":day}));
    assert_eq!(ids(&details), json!([note["id"]]));
    assert_eq!(details["items"][0]["tasksCompleted"], 1);
    let scope = criteria([
        field("type", "page"),
        field("state", "active"),
        term("activity"),
    ]);
    let expect_completion_dates = || {
        for (granularity, date) in [("day", day.as_str()), ("month", &day[..7])] {
            assert_eq!(
                f.call(
                    "read_calendar_buckets",
                    json!({"query":scope,"field":"completed","startDate":day,"endDate":day,"granularity":granularity})
                ),
                json!({"buckets":[{"date":date,"count":1}]})
            );
            let mut query = scope.clone();
            query.clauses.push(field("completed", date));
            assert_eq!(
                ids(&f.call("query_items", json!({"query":query}))),
                json!([note["id"]])
            );
        }
    };
    expect_completion_dates();
    let completed_tasks = || {
        f.call(
            "query_note_tasks",
            json!({"query":scope,"taskQuery":criteria([field("completed", &day)]),"status":"completed"}),
        )
    };
    assert_eq!(completed_tasks()["items"][0]["taskId"], task["id"]);
    f.call("mutate_note_task",json!({"noteId":note["id"],"change":{"kind":"reopen","taskId":task["id"],"revision":completed["version"]}}));
    assert_eq!(completed_tasks()["count"], 0);
    expect_completion_dates();
    f.error(
        "read_dashboard_analytics",
        json!({"startDate":"2026-02-30","endDate":day}),
        StatusCode::BAD_REQUEST,
    );
}

#[test]
fn paragraph_labels_retain_formatting_and_support_shared_classification_and_removal() {
    let f = Fixture::new(false);
    let first=f.call("create_item",json!({"meta":{"type":"page","title":"Source A"},"content":{"document": {"type":"doc","content":[{"type":"paragraph","attrs":{"labels":["bibliography_key","point_to_remember"]},"content":[{"type":"text","text":"A formatted "},{"type":"text","text":"citation","marks":[{"type":"strong"}]}]},{"type":"paragraph","attrs":{"labels":["point_to_remember"]},"content":[{"type":"text","text":"Another point"}]},{"type":"box","attrs":{"kind":"quote"},"content":[{"type":"paragraph","attrs":{"labels":["quoted_section"]},"content":[{"type":"text","text":"Quoted paragraph"}]}]}]}}}));
    for offset in [0, 1] {
        let points = f.call(
            "query_label_passages",
            json!({"label":"point_to_remember","limit":1,"offset":offset}),
        );
        assert_eq!(points["count"], 2);
        assert_eq!(points["items"].as_array().unwrap().len(), 1);
    }
    let classified = f.call("query_label_passages", json!({"label":"bibliography_key"}));
    assert_eq!(classified["count"], 1);
    assert_eq!(classified["items"][0]["itemId"], first["id"]);
    assert!(
        classified["items"][0]["fragment"]
            .to_string()
            .contains("\"type\":\"strong\"")
    );
    uuid::Uuid::parse_str(classified["items"][0]["blockId"].as_str().unwrap()).unwrap();
    assert_eq!(
        f.call("query_label_passages", json!({"label":"quoted_section"}))["count"],
        1
    );
    let second=f.call("create_item",json!({"meta":{"type":"page","title":"Source B"},"content":{"document": {"type":"doc","content":[{"type":"paragraph","attrs":{"labels":["bibliography_key"]},"content":[{"type":"text","text":"Competing reference"}]}]}}}));
    let shared = f.call("query_label_passages", json!({"label":"bibliography_key"}));
    assert_eq!(shared["count"], 2);
    assert_eq!(shared["items"].as_array().unwrap().len(), 2);
    f.call("update_item",json!({"id":first["id"],"version":first["version"],"meta":first["meta"],"content":page_content("No key here")}));
    let remaining = f.call("query_label_passages", json!({"label":"bibliography_key"}));
    assert_eq!(remaining["count"], 1);
    assert_eq!(remaining["items"][0]["itemId"], second["id"]);
}

#[test]
fn upcoming_holds_tasks_starting_later_and_each_open_task_is_in_one_list() {
    let f = Fixture::new(false);
    let note = f.page("Plans", "Things to do");
    // Two days or more either way, so the project's time zone can't move a date across today.
    let today: jiff::civil::Date = Timestamp::now().to_string()[..10].parse().unwrap();
    let day = |offset: i64| (today + jiff::Span::new().days(offset)).to_string();
    let task = |text: &str, meta: Value| {
        let created = f.call(
            "mutate_note_task",
            json!({"noteId":note["id"],"change":{"kind":"create","text":text}}),
        );
        if meta.as_object().is_some_and(|meta| !meta.is_empty()) {
            f.call(
                "update_item_meta",
                json!({"id":created["id"],"version":created["version"],"meta":meta}),
            );
        }
    };
    task("Overdue", json!({"due_date": day(-2)}));
    task("Due later", json!({"due_date": day(4)}));
    task("Starts soon", json!({"start_date": day(2)}));
    task("Started", json!({"start_date": day(-3)}));
    task("Someday", json!({}));
    // Due later and starting later, in the order they next ask for attention.
    let list = |clauses: Value| {
        let found = f.call(
            "query_note_tasks",
            json!({"query":criteria([field("type", "page")]),"taskQuery":{"version":1,"clauses":clauses,"sort":[]},"status":"open"}),
        );
        found["items"]
            .as_array()
            .unwrap()
            .iter()
            .map(|task| task["text"].as_str().unwrap().to_owned())
            .collect::<Vec<_>>()
    };
    let due = list(
        json!([{"polarity":"required","predicate":{"kind":"field","field":"due_date","operator":"lte","value":"today"}}]),
    );
    let upcoming = list(
        json!([{"polarity":"required","predicate":{"kind":"field","field":"due_or_start","operator":"gt","value":"today"}}]),
    );
    let anytime = list(json!([
        {"polarity":"excluded","predicate":{"kind":"has","field":"due_date"}},
        {"polarity":"excluded","predicate":{"kind":"field","field":"start_date","operator":"gt","value":"today"}}
    ]));
    assert_eq!(due, ["Overdue"]);
    assert_eq!(upcoming, ["Starts soon", "Due later"]);
    assert_eq!(anytime, ["Started", "Someday"]);
}
