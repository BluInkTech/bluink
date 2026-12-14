// SPDX-License-Identifier: MPL-2.0
// Copyright (c) 2023–2026 BluInk

use super::support::*;
use axum::http::StatusCode;
use serde_json::{Value, json};

#[test]
fn reusable_theme_rpc_round_trips_revisions_and_assets_without_an_index() {
    let f = Fixture::new(false);
    let initial_items = crate::domain::project::item::list_project_item_ids(f.root.path()).unwrap();
    assert_eq!(
        f.call("list_publication_themes", json!({}))
            .as_array()
            .unwrap()
            .len(),
        2
    );
    let builtin = f.call(
        "read_publication_theme_package",
        json!({"themeId":"classic"}),
    );
    f.error(
        "delete_publication_theme",
        json!({"themeId":"classic","revision":builtin["summary"]["revision"]}),
        StatusCode::BAD_REQUEST,
    );
    let created = f.call("create_publication_theme", json!({"name":"Research 文学"}));
    let id = &created["summary"]["id"];
    let revision = &created["summary"]["revision"];
    let mut definition = created["definition"].clone();
    definition["root"]["fontSize"] = json!("14pt");
    let request = json!({"themeId":id,"revision":revision,"definition":definition});
    let validation = f.call("validate_publication_theme", request.clone());
    for target in ["html", "site", "pdf", "docx", "epub"] {
        assert_eq!(
            validation["resolved"][target]["rootFontSizePt"].as_f64(),
            Some(14.0)
        );
    }
    assert_eq!(
        f.call("read_publication_theme_package", json!({"themeId":id}))["summary"]["revision"],
        *revision
    );
    let updated = f.call("update_publication_theme", request.clone());
    assert_eq!(updated["definition"]["root"]["fontSize"], "14pt");
    assert!(
        f.error("update_publication_theme", request, StatusCode::BAD_REQUEST)
            .contains("Version conflict")
    );
    let duplicate = f.call("duplicate_publication_theme", json!({"themeId":"classic","revision":builtin["summary"]["revision"],"name":"Custom Classic"}));
    assert_ne!(duplicate["summary"]["id"], "classic");
    assert_eq!(duplicate["assets"], builtin["assets"]);
    f.error("update_publication_theme", json!({"themeId":"classic","revision":builtin["summary"]["revision"],"definition":builtin["definition"]}), StatusCode::BAD_REQUEST);
    assert_eq!(
        f.call(
            "delete_publication_theme",
            json!({"themeId":id,"revision":updated["summary"]["revision"]})
        ),
        json!({"deleted":true})
    );
    f.error(
        "read_publication_theme_package",
        json!({"themeId":id}),
        StatusCode::BAD_REQUEST,
    );
    assert_eq!(
        f.call("list_publication_themes", json!({}))
            .as_array()
            .unwrap()
            .len(),
        3
    );
    assert_eq!(
        crate::domain::project::item::list_project_item_ids(f.root.path()).unwrap(),
        initial_items
    );
}

#[test]
fn the_start_page_persists_and_workspace_operations_are_gone() {
    let mut f = Fixture::new(true);
    let all = f.call("list_smart_folders", json!({}))[0].clone();
    let today = f.call("list_dashboards", json!({}))[0].clone();
    assert_eq!(today["title"], "Today");
    let desk = f.call(
        "create_dashboard",
        json!({"folderId": all["id"], "title": "Desk"}),
    );
    let page = json!({"kind": "dashboard", "id": desk["id"]});
    let context = f.call("set_start_page", json!({"page": page}));
    assert_eq!(context["startPage"], page);
    f.error(
        "set_start_page",
        json!({"page": {"kind": "dashboard", "id": all["id"]}}),
        StatusCode::BAD_REQUEST,
    );
    for name in [
        "set_start_dashboard",
        "set_start_view",
        "create_folder_from_setup",
        "read_workspace_context",
        "remove_workspace",
        "resolve_workspace_notes",
        "create_workspace_from_setup",
        "set_note_pin",
    ] {
        f.error(name, json!({}), StatusCode::NOT_FOUND);
    }
    f.reopen(true);
    assert_eq!(f.call("read_project_context", json!({})), context);
}

#[test]
fn theme_inspection_supports_all_targets_without_an_index() {
    let f = Fixture::new(false);
    let mut hashes = std::collections::HashSet::new();
    for format in ["pdf", "html", "site"] {
        let theme = f.call(
            "read_publication_theme",
            json!({"themeId":"classic","format":format}),
        );
        assert_eq!(theme["id"], "classic");
        assert_eq!(theme["origin"], "builtin");
        assert_eq!(
            theme["resolved"]["styles"]["body"]["fontFamily"],
            "source-serif-4"
        );
        let hash = theme["sha256"].as_str().unwrap();
        assert_eq!(hash.len(), 64);
        assert!(hash.chars().all(|c| c.is_ascii_hexdigit()));
        hashes.insert(hash.to_owned());
    }
    assert_eq!(hashes.len(), 1);
    assert!(
        f.error(
            "read_publication_theme",
            json!({"themeId":"classic","format":"word"}),
            StatusCode::BAD_REQUEST
        )
        .contains("Choose PDF, Word, HTML, or site")
    );
    let status: Value = serde_json::from_str(&f.app.status().unwrap()).unwrap();
    assert!(status["index"].is_null());
}
