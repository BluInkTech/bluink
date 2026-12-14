// SPDX-License-Identifier: MPL-2.0
// Copyright (c) 2023–2026 BluInk

//! Development-only generation from the types used by Rust dispatch and serde.

use crate::domain::project::types::{CoverGradient, FacetKind, ItemState, ItemType, ViewKind};
use crate::structured_query::fixtures::{criteria, tag};
use std::{
    collections::{BTreeMap, HashSet},
    fmt::Write,
    path::PathBuf,
};
use ts_rs::{Config, TS, TypeVisitor};

const HEADER: &str = "// SPDX-License-Identifier: MIT\n// See backend/contracts/LICENSE.\n// Generated from Rust; do not edit.\n// Run npm run contracts:generate from the repository root.\n\n";

pub(crate) struct Registry {
    config: Config,
    visited: HashSet<std::any::TypeId>,
    declarations: BTreeMap<String, String>,
    operations: BTreeMap<&'static str, (String, String, &'static str)>,
}
impl TypeVisitor for Registry {
    fn visit<T: TS + 'static + ?Sized>(&mut self) {
        if !self.visited.insert(std::any::TypeId::of::<T>()) {
            return;
        }
        if T::output_path().is_some() {
            let name = T::ident(&self.config);
            let declaration = T::decl(&self.config);
            if let Some(existing) = self.declarations.insert(name.clone(), declaration.clone()) {
                assert_eq!(
                    existing, declaration,
                    "Conflicting generated type name: {name}"
                );
            }
        }
        T::visit_dependencies(self);
        T::visit_generics(self);
    }
}
impl Registry {
    pub(crate) fn operation<Q: TS + 'static, R: TS + 'static>(
        &mut self,
        name: &'static str,
        method: &'static str,
    ) {
        self.visit::<Q>();
        self.visit::<R>();
        let request = if method == "GET" {
            "undefined".to_owned()
        } else {
            Q::name(&self.config)
        };
        assert!(
            self.operations
                .insert(name, (request, R::name(&self.config), method))
                .is_none()
        );
    }
}
fn directory() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("contracts/generated")
}
fn generated() -> Vec<(&'static str, String)> {
    let mut registry = Registry {
        config: Config::new().with_large_int("number"),
        visited: HashSet::new(),
        declarations: BTreeMap::new(),
        operations: BTreeMap::new(),
    };
    crate::application::operations::contracts(&mut registry);
    registry.visit::<crate::domain::publication::PublicationContent>();
    registry.visit::<crate::domain::publication::theme_format::Definition>();
    registry.visit::<crate::domain::publication::theme_format::Overrides>();
    registry.visit::<crate::domain::publication::theme_format::ResolvedTheme>();
    registry.visit::<crate::http::uploads::Uploaded>();
    registry.visit::<crate::http::RpcFailure>();
    registry.visit::<crate::domain::project::types::WritingGoalContent>();
    registry.visit::<crate::domain::project::folders::SmartFolderContent>();
    // A tab's layout, which its type flattens.
    registry.visit::<crate::domain::project::folders::ViewSettings>();
    registry.visit::<crate::domain::project::types::ViewKind>();
    registry.visit::<crate::domain::project::widgets::WidgetConstraint>();
    let mut types = HEADER.to_owned();
    for declaration in registry.declarations.values() {
        writeln!(types, "export {declaration}").unwrap();
    }
    types.push_str("\nexport type Api = {\n");
    let mut runtime = HEADER.to_owned() + "export const rpcMethods = {\n";
    for (name, (request, response, method)) in &registry.operations {
        writeln!(
            types,
            "  {name}: {{ method: '{method}'; request: {request}; response: {response} }}"
        )
        .unwrap();
        writeln!(runtime, "  {name}: '{method}',").unwrap();
    }
    types.push_str("}\n");
    runtime.push_str("} as const\n\n");
    for (name, values) in [
        ("ItemType", ItemType::VALUES),
        ("ItemState", ItemState::VALUES),
        ("FacetKind", FacetKind::VALUES),
        ("CoverGradient", CoverGradient::VALUES),
        ("ViewKind", ViewKind::VALUES),
    ] {
        writeln!(runtime, "export const {name} = {{").unwrap();
        for (key, value) in values {
            writeln!(runtime, "  {}: '{value}',", key.to_uppercase()).unwrap();
        }
        runtime.push_str("} as const\n\n");
    }
    writeln!(
        runtime,
        "export const dashboardWidgetConstraints = {} satisfies import('./types.js').WidgetConstraint[]",
        serde_json::to_string(&crate::domain::project::widgets::definitions()).unwrap()
    )
    .unwrap();
    writeln!(
        runtime,
        "export const dashboardWidgetTitleLength = {}",
        crate::domain::project::widgets::TITLE_LENGTH
    )
    .unwrap();
    writeln!(
        runtime,
        "export const dashboardDescriptionLength = {}",
        crate::domain::project::widgets::DESCRIPTION_LENGTH
    )
    .unwrap();
    writeln!(
        runtime,
        "export const smartFolderTitleLength = {}",
        crate::domain::project::folders::TITLE_LENGTH
    )
    .unwrap();
    writeln!(
        runtime,
        "export const orderKeyLength = {}",
        crate::domain::project::position::MAX_LENGTH
    )
    .unwrap();
    writeln!(
        runtime,
        "export const assetImageWidths = {:?} as const",
        crate::http::sized_images::WIDTHS
    )
    .unwrap();
    vec![
        ("types.ts", types),
        ("runtime.ts", runtime),
        ("wire.ts", wire_examples()),
    ]
    .into_iter()
    .map(|(file, source)| {
        let lines = source
            .lines()
            .map(str::trim_end)
            .collect::<Vec<_>>()
            .join("\n");
        (file, format!("{}\n", lines.trim_end()))
    })
    .collect()
}
fn wire_examples() -> String {
    use crate::application::operations::Request;
    use crate::records::items::PublicItem;
    use serde_json::json;
    let id = "00000000-0000-7000-8000-000000000501";
    let mut source = HEADER.to_owned()
        + "import type { Api, PublicItem, OutlineNode, TaskRecord, ThemeSnapshot, PublicationThemeDefinition, PublicationThemeOverrides, ResolvedPublicationTheme } from './types.js'\n\n";
    let requests = [
        (
            "validate_query",
            json!({"document":{"version":1,"clauses":[{"polarity":"required","predicate":{"kind":"tag","id":"00000000-0000-7000-8000-000000000601"}}],"sort":[]}}),
        ),
        ("read_query_capabilities", json!({})),
        (
            "query_items",
            json!({"query":criteria([tag("00000000-0000-7000-8000-000000000601")]), "limit":null}),
        ),
        ("read_item", json!({"id":id})),
        (
            "read_map",
            json!({"query":criteria([tag("00000000-0000-7000-8000-000000000601")]),"search":null,"groupBy":{"kind":"tag"},"edges":"links","mode":"notes"}),
        ),
        ("read_items", json!({"ids":[id]})),
        ("create_item", json!({})),
        ("read_export", json!({"jobId":"job"})),
        (
            "mutate_note_task",
            json!({"noteId":id,"change":{"kind":"complete","taskId":"task-1","revision":"revision-1"}}),
        ),
        (
            "create_export",
            json!({"source":{"kind":"note","id":id},"format":"pdf","start":false,"themeId":"classic","outsideLinks":"error","profile":"default"}),
        ),
    ];
    for (operation, value) in requests.into_iter().chain(folder_requests(id)) {
        Request::decode(operation, &serde_json::to_vec(&value).unwrap()).unwrap();
        writeln!(
            source,
            "export const {operation} = {value} satisfies Api['{operation}']['request']"
        )
        .unwrap();
    }
    let item: PublicItem = serde_json::from_value(json!({
        "id":id, "version":"revision-1", "createdAt":"2026-10-10T12:00:00Z", "modifiedAt":"2026-10-10T12:00:00Z",
        "meta":{"type":"page", "title":"Example", "custom":42}, "content":{"document":{"type":"doc","content":[{"type":"paragraph"}]}}
    })).unwrap();
    let task: crate::records::TaskRecord = serde_json::from_value(json!({
        "noteId":id,"taskId":"task-1","revision":"revision-1","noteTitle":"Example","text":"Read the chapter",
        "createdAt":item.created_at,"modifiedAt":item.modified_at,"completedAt":null,"dueDate":null,
        "properties":{"context":"calls"},"notes":"Ask about the second half.",
        "checklist":[{"id":"step-1","text":"Find the page","done":true}]
    })).unwrap();
    let outline = json!({"kind":"page", "pageId":id, "children":[]});
    let _: crate::domain::publication::OutlineNode =
        serde_json::from_value(outline.clone()).unwrap();
    let theme = crate::export_jobs::theme::capture_theme(
        std::path::Path::new("/unused-contract-fixture-root"),
        "classic",
        crate::domain::publication::plan::PublicationFormat::Html,
    )
    .unwrap();
    let portable: crate::domain::publication::theme_format::Definition = serde_json::from_str(
        include_str!("../test-fixtures/publication/portable-theme.json"),
    )
    .unwrap();
    let overrides = crate::domain::publication::theme_format::Overrides::default();
    theme_wire_examples(&mut source, &theme, &portable);
    let resolved =
        crate::domain::publication::theme_format::resolve(&portable, "docx", &overrides).unwrap();
    for (name, ty, value) in [
        ("item", "PublicItem", serde_json::to_value(&item).unwrap()),
        ("task", "TaskRecord", serde_json::to_value(task).unwrap()),
        ("outline", "OutlineNode", outline),
        (
            "theme",
            "ThemeSnapshot",
            serde_json::to_value(theme).unwrap(),
        ),
        (
            "portableTheme",
            "PublicationThemeDefinition",
            serde_json::to_value(portable).unwrap(),
        ),
        (
            "portableOverrides",
            "PublicationThemeOverrides",
            serde_json::to_value(overrides).unwrap(),
        ),
        (
            "resolvedTheme",
            "ResolvedPublicationTheme",
            serde_json::to_value(resolved).unwrap(),
        ),
    ] {
        writeln!(source, "export const {name} = {value} satisfies {ty}").unwrap();
    }
    let serialized = serde_json::to_value(&item).unwrap();
    assert!(serialized.get("revision").is_none());
    assert_eq!(serialized["version"], "revision-1");
    assert!(serialized.get("tags").is_none());
    source
}

#[test]
fn generated_contracts_match_rust_and_wire_examples() {
    for (file, expected) in generated() {
        let actual = std::fs::read_to_string(directory().join(file))
            .expect("Run npm run contracts:generate");
        assert_eq!(
            actual, expected,
            "Run npm run contracts:generate after changing the contract."
        );
    }
}

/// Smart folder, dashboard and start page requests, as the browser sends
/// them.
fn folder_requests(id: &str) -> [(&'static str, serde_json::Value); 9] {
    use serde_json::json;
    let rules = criteria([tag("00000000-0000-7000-8000-000000000601")]);
    let tab = "00000000-0000-7000-8000-000000000502";
    [
        ("read_project_context", json!({})),
        ("set_start_page", json!({"page":{"kind":"folder","id":id}})),
        ("list_dashboards", json!({})),
        (
            "create_dashboard",
            json!({"folderId":id,"title":"Weekly review","description":"Fridays.","widgets":[
                {"id":id,"title":"Projects","description":"Those still moving.","folderId":id,"config":{"kind":"view","tabs":[
                    {"id":tab,"title":"Active","kind":"table","query":rules,"table":{"columns":[{"field":"title"}]}}
                ]}},
                {"id":tab,"config":{"kind":"links","links":[{"target":{"kind":"dashboard","id":id},"label":"Home"}]}}
            ],"place":{"kind":"first"}}),
        ),
        (
            "update_dashboard",
            json!({"id":id,"version":"revision-1","folderId":id,"description":null,"place":{"kind":"after","id":id}}),
        ),
        (
            "create_smart_folder",
            json!({"title":"Drafts","query":rules,"calendarField":"meta.due_date","place":{"kind":"last"}}),
        ),
        (
            "update_smart_folder",
            json!({"id":id,"version":"revision-1","calendarField":null,"defaultDashboardId":id,"place":{"kind":"after","id":id}}),
        ),
        ("resolve_notes", json!({"query":rules,"ids":[id],"limit":5})),
        // A folder's tags, counted over its rules.
        (
            "read_facet_counts",
            json!({"kind":"tag","keys":[],"query":rules}),
        ),
    ]
}

fn theme_wire_examples(
    source: &mut String,
    theme: &crate::domain::publication::theme::ThemeSnapshot,
    portable: &crate::domain::publication::theme_format::Definition,
) {
    use crate::application::operations::Request;
    use serde_json::json;
    for (operation, value) in [
        ("create_publication_theme", json!({"name":"Research"})),
        (
            "read_publication_theme_package",
            json!({"themeId":"classic"}),
        ),
        ("list_publication_themes", json!({})),
        (
            "duplicate_publication_theme",
            json!({"themeId":"classic","revision":theme.sha256,"name":"Custom"}),
        ),
        (
            "update_publication_theme",
            json!({"themeId":portable.id,"revision":theme.sha256,"definition":portable}),
        ),
        (
            "validate_publication_theme",
            json!({"themeId":portable.id,"revision":theme.sha256,"definition":portable}),
        ),
        (
            "delete_publication_theme",
            json!({"themeId":"custom","revision":theme.sha256}),
        ),
        (
            "preview_publication_theme",
            json!({"themeId":portable.id,"revision":theme.sha256,"definition":portable,"format":"docx","start":true}),
        ),
    ] {
        Request::decode(operation, &serde_json::to_vec(&value).unwrap()).unwrap();
        writeln!(
            source,
            "export const {operation} = {value} satisfies Api['{operation}']['request']"
        )
        .unwrap();
    }
}
#[test]
#[ignore = "Explicit developer command writes checked-in contracts."]
fn regenerate() {
    std::fs::create_dir_all(directory()).unwrap();
    for (file, contents) in generated() {
        std::fs::write(directory().join(file), contents).unwrap();
    }
}

#[test]
fn operation_registry_covers_http_fixtures() {
    let mut registry = Registry {
        config: Config::new().with_large_int("number"),
        visited: HashSet::new(),
        declarations: BTreeMap::new(),
        operations: BTreeMap::new(),
    };
    crate::application::operations::contracts(&mut registry);
    let fixture: serde_json::Value =
        serde_json::from_str(include_str!("../test-fixtures/http-contract.json")).unwrap();
    let names = fixture
        .as_object()
        .unwrap()
        .keys()
        .map(String::as_str)
        .collect::<Vec<_>>();
    assert_eq!(
        registry.operations.keys().copied().collect::<Vec<_>>(),
        names
    );
}
