// SPDX-License-Identifier: MPL-2.0
// Copyright (c) 2023–2026 BluInk

use super::*;
use crate::application::commands::{
    CommandRequest, CommandResult, ExportRequest, ListRequest, PublicationRequest,
};
use crate::domain::project::types::ItemType;
use crate::domain::publication::{LinkDepth, OutsideLinks, PdfProfile, plan::PublicationFormat};
use crate::structured_query::fixtures::{criteria, tag};

const HOME: &str = "00000000-0000-7000-8000-000000000501";
const CHAPTER: &str = "00000000-0000-7000-8000-000000000502";
const FICTION: &str = "00000000-0000-7000-8000-000000000509";

fn run(app: &Application, request: CommandRequest) -> Result<Value> {
    serde_json::to_value(app.execute_command(request)?).map_err(error::internal_error)
}

/// Checks a note export without writing a file.
fn check(format: PublicationFormat, note: &str) -> ExportRequest {
    ExportRequest {
        format,
        note: note.to_owned(),
        output: None,
        linked: None,
        outside: OutsideLinks::Error,
        profile: PdfProfile::Default,
        theme: "classic".to_owned(),
        trust: None,
    }
}

fn export(app: &Application, request: ExportRequest) -> Result<Value> {
    run(app, CommandRequest::Export(request))
}

fn publication_command(app: &Application, request: PublicationRequest) -> Result<Value> {
    run(app, CommandRequest::Publication(request))
}

fn pages(app: &Application) {
    app.initialize_sync().unwrap();
    crate::application::item_writes::write_item_input(
        &app.root,
        json!({"id": FICTION, "meta": {"type": "tag"}, "content": {"name": "Fiction"}}),
        None,
        &app.activity_date().unwrap(),
    )
    .unwrap();
    for (id, title) in [(HOME, "Home"), (CHAPTER, "Chapter")] {
        crate::application::item_writes::write_item_input(
            &app.root,
            json!({"id": id, "meta": {"type": "page", "title": title, "lang": "en"},
                "tags": [FICTION], "content": {"document": {"type": "doc", "content": [{"type": "paragraph",
                    "content": [{"type": "text", "text": format!("{title} body.")}]}]}}}),
            None,
            &app.activity_date().unwrap(),
        )
        .unwrap();
    }
}

fn publication(app: &Application, collection: bool) -> String {
    let input = json!({"title": "Command book", "content": {
        "kind": "publication", "selectedOutput": "pdf",
        "rootPageId": HOME, "outline": if collection {
            json!([{"kind": "section", "id": "00000000-0000-7000-8000-000000000503", "title": "Chapters", "children": [
                {"kind": "collection", "id": "00000000-0000-7000-8000-000000000504", "title": "Fiction", "query": criteria([tag(FICTION)])}
            ]}])
        } else { json!([{"kind": "page", "pageId": CHAPTER, "children": []}]) },
        "selectionRules": [], "themeId": "classic", "targets": {
            "pdf": {"profile": "default", "outsideLinks": "error"},
            "html": {"outsideLinks": "error"},"docx": {"outsideLinks": "error"},"epub":{"outsideLinks": "error"},
            "site": {"layout": "documentation", "outsideLinks": "error"}
        }
    }});
    std::fs::write(app.root.join("publication.json"), input.to_string()).unwrap();
    publication_command(
        app,
        PublicationRequest::Create {
            input: app.root.join("publication.json"),
        },
    )
    .unwrap()["value"]
        .as_str()
        .unwrap()
        .to_owned()
}

#[test]
fn standalone_commands_validate_and_plan_without_an_http_listener() {
    let project = TestProject::new("cli-note");
    let app = project.application();
    pages(&app);
    for format in [
        PublicationFormat::Pdf,
        PublicationFormat::Docx,
        PublicationFormat::Html,
    ] {
        let plan = export(&app, check(format, HOME)).unwrap();
        assert_eq!(plan["value"]["pageId"], HOME);
        assert_eq!(plan["value"]["title"], "Home");
    }
    for (request, message) in [
        (
            ExportRequest {
                profile: PdfProfile::Accessible,
                ..check(PublicationFormat::Html, HOME)
            },
            "--profile applies only to PDF",
        ),
        (
            ExportRequest {
                trust: Some("ABC".to_owned()),
                ..check(PublicationFormat::Pdf, HOME)
            },
            "lowercase hash",
        ),
        (
            ExportRequest {
                output: Some("relative.html".into()),
                ..check(PublicationFormat::Html, HOME)
            },
            "must be absolute",
        ),
        (
            check(PublicationFormat::Site, HOME),
            "Use bluink publication",
        ),
        (
            check(PublicationFormat::Html, "bad"),
            "Invalid Bluink item id",
        ),
    ] {
        let error = export(&app, request).unwrap_err();
        assert!(matches!(error, ApplicationError::InvalidRequest(_)));
        assert!(error.to_string().contains(message), "{error}");
    }
    for (search, matches) in [
        ("chapter", true),
        ("body   chapter", true),
        ("\"body\" chapter", true),
        ("chapter missing", false),
        ("chapter and body", false),
    ] {
        let notes = run(
            &app,
            CommandRequest::List(ListRequest {
                kind: ItemType::Page,
                search: Some(search.to_owned()),
                limit: 10,
            }),
        )
        .unwrap();
        assert_eq!(notes["kind"], "items");
        let items = notes["value"].as_array().unwrap();
        assert_eq!(items.len(), usize::from(matches), "{search:?}: {items:?}");
        if matches {
            assert_eq!(items[0]["id"], CHAPTER);
            assert_eq!(items[0]["title"], "Chapter");
            assert!(items[0]["modifiedAt"].is_string());
        }
    }
    app.stop_sync().unwrap();
    assert!(export(&app, check(PublicationFormat::Html, HOME)).is_err());
    project.close().unwrap();
}

#[test]
fn linked_commands_plan_every_format_without_an_http_listener() {
    let project = TestProject::new("cli-linked");
    let app = project.application();
    pages(&app);
    let page = crate::store::snapshots::read_project_item(&app.root, HOME)
        .unwrap()
        .unwrap();
    crate::application::item_writes::write_item_input(&app.root, json!({"id":HOME,"meta":{},"content":{"document": {"type":"doc","content":[{"type":"paragraph","content":[{"type":"text","text":"Chapter","marks":[{"type":"link","attrs":{"href":format!("/?note={CHAPTER}")}}]}]}]}}}), page["revision"].as_str(), &app.activity_date().unwrap()).unwrap();
    for (format, target) in [
        (PublicationFormat::Pdf, "pdf"),
        (PublicationFormat::Docx, "docx"),
        (PublicationFormat::Html, "site"),
    ] {
        let plan = export(
            &app,
            ExportRequest {
                linked: Some(LinkDepth::Direct),
                ..check(format, HOME)
            },
        )
        .unwrap();
        assert_eq!(plan["kind"], "publication_plan");
        assert_eq!(plan["value"]["sourceKind"], "linked_pages");
        assert_eq!(plan["value"]["format"], target);
        assert_eq!(plan["value"]["pages"].as_array().unwrap().len(), 2);
    }
    app.stop_sync().unwrap();
    project.close().unwrap();
}

#[test]
fn static_publication_create_inspect_and_plan_share_canonical_rules_with_the_project_database() {
    let project = TestProject::new("cli-static-publication");
    let app = project.application();
    pages(&app);
    let id = publication(&app, false);
    let item = publication_command(&app, PublicationRequest::Inspect { id: id.clone() }).unwrap();
    assert_eq!(item["value"]["meta"]["type"], "publication");
    assert!(item["value"]["revision"].is_string());
    for format in [
        PublicationFormat::Pdf,
        PublicationFormat::Docx,
        PublicationFormat::Html,
        PublicationFormat::Site,
    ] {
        let plan = publication_command(
            &app,
            PublicationRequest::Plan {
                id: id.clone(),
                format,
            },
        )
        .unwrap();
        assert_eq!(plan["kind"], "publication_plan");
        assert_eq!(plan["value"]["pages"].as_array().unwrap().len(), 2);
    }
    std::fs::write(
        app.root.join("invalid.json"),
        r#"{"title":"Invalid","content":{}}"#,
    )
    .unwrap();
    let before = crate::domain::project::item::list_project_item_ids(&app.root).unwrap();
    assert!(
        publication_command(
            &app,
            PublicationRequest::Create {
                input: app.root.join("invalid.json"),
            }
        )
        .is_err()
    );
    assert_eq!(
        crate::domain::project::item::list_project_item_ids(&app.root).unwrap(),
        before
    );
    app.stop_sync().unwrap();
    project.close().unwrap();
}

#[test]
fn two_applications_resolve_the_same_committed_publication_membership() {
    let project = TestProject::new("cli-query-publication");
    let app = project.application();
    pages(&app);
    let id = publication(&app, true);
    let first = publication_command(
        &app,
        PublicationRequest::Plan {
            id: id.clone(),
            format: PublicationFormat::Html,
        },
    )
    .unwrap();
    let membership = &first["value"]["collections"][0]["resolvedIds"];
    assert_eq!(membership, &json!([CHAPTER, HOME]));
    let other = project.application();
    let next = publication_command(
        &other,
        PublicationRequest::Plan {
            id,
            format: PublicationFormat::Html,
        },
    )
    .unwrap();
    assert_eq!(&next["value"]["collections"][0]["resolvedIds"], membership);
    app.stop_sync().unwrap();
    other.stop_sync().unwrap();
    project.close().unwrap();
}

#[test]
fn commands_do_not_create_missing_projects_and_hold_plans_typed() {
    let project = TestProject::new("cli-missing-project");
    let app = project.application();
    assert!(!app.root.exists());
    let error = export(&app, check(PublicationFormat::Html, HOME)).unwrap_err();
    assert!(error.to_string().contains("No Bluink project exists"));
    assert!(error.to_string().contains("bluink init"));
    assert!(!app.root.exists());
    pages(&app);
    let result = app
        .execute_command(CommandRequest::Export(check(PublicationFormat::Html, HOME)))
        .unwrap();
    let CommandResult::PagePlan(plan) = result else {
        panic!("Expected a typed article plan")
    };
    let item = crate::store::snapshots::read_project_item(&app.root, HOME)
        .unwrap()
        .unwrap();
    crate::application::item_writes::write_item_input(
        &app.root,
        json!({"id": HOME, "meta": {"title": "Changed after planning"}}),
        item["revision"].as_str(),
        &app.activity_date().unwrap(),
    )
    .unwrap();
    let output = app.root.join("stale.html");
    let error = crate::export_jobs::render_article(
        &app.root,
        &plan,
        Some(&output),
        None,
        &app.export_resources(),
    )
    .err()
    .unwrap();
    assert!(error.to_string().contains("changed"), "{error}");
    assert!(!output.exists());
    app.stop_sync().unwrap();
    project.close().unwrap();
}
