// SPDX-License-Identifier: MPL-2.0
// Copyright (c) 2023–2026 BluInk

use super::{Folder, import};
use crate::domain::project::{config::PROJECT_FORMAT_VERSION, edge_files, identity::ItemId};
use crate::store::{Store, commands::assemble_item, item, project};
use serde_json::{Value, json};
use uuid::Uuid;

/// The tag on the imported page, a reference without a tag record.
const TAG: &str = "01a0e2a0-0000-7000-8000-000000007001";

/// The page's edge file in a portable folder.
fn edge_file(root: &std::path::Path, page: &Value) -> std::path::PathBuf {
    root.join(edge_files::path_for(
        edge_files::TAG,
        &ItemId::try_from(page["id"].as_str().unwrap()).unwrap(),
    ))
}

fn source() -> (tempfile::TempDir, Value, Value) {
    let source = tempfile::tempdir().unwrap();
    let (start, folder) = crate::domain::project::folders::starter_items("UTC");
    let page = assemble_item(&json!({"meta":{"type":"page","title":"An imported page"},"content":{"document":{"type":"doc","content":[{"type":"paragraph","attrs":{"id":"paragraph-1"},"content":[{"type":"text","text":"A durable imported paragraph"}]}]}}}),None,"UTC").unwrap();
    let config = json!({"id":Uuid::now_v7().to_string(),"format":"bluink-project","formatVersion":PROJECT_FORMAT_VERSION,"startPage":{"kind":"dashboard","id":start},"analytics":{"timezone":"UTC"}});
    std::fs::write(
        source.path().join("bluink.json"),
        serde_json::to_vec(&config).unwrap(),
    )
    .unwrap();
    for value in folder.iter().chain([&page]) {
        let path = ItemId::try_from(value["id"].as_str().unwrap())
            .unwrap()
            .path(source.path());
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, serde_json::to_vec(value).unwrap()).unwrap();
    }
    let edges = edge_file(source.path(), &page);
    std::fs::create_dir_all(edges.parent().unwrap()).unwrap();
    std::fs::write(
        edges,
        format!(
            "{}	{TAG}
",
            page["id"].as_str().unwrap()
        ),
    )
    .unwrap();
    (source, page, config)
}

#[test]
fn folder_import_preserves_project_items_and_statistics_without_local_writing() {
    let (source, page, config) = source();
    // A checkpoint's stats record arrives as statistics, not as new writing.
    let stats = source
        .path()
        .join(format!("stats/2026/11/09/{}.json", Uuid::now_v7()));
    std::fs::create_dir_all(stats.parent().unwrap()).unwrap();
    std::fs::write(
        &stats,
        serde_json::to_vec(&json!({"activity":[{"day":"2026-11-08","page":page["id"],
        "wordsAdded":12,"wordsDeleted":3,"editingEvents":2,"tasksCompleted":1}]}))
        .unwrap(),
    )
    .unwrap();
    let parent = tempfile::tempdir().unwrap();
    let destination = parent.path().join("local");
    let mut phases = Vec::new();
    import(
        &Folder::open(source.path()).unwrap(),
        &destination,
        |phase, _, _| phases.push(phase.to_owned()),
    )
    .unwrap();
    source.close().unwrap();
    let store = Store::open(&destination).unwrap();
    store
        .read(|tx| {
            assert_eq!(project::read_config(tx)?, config);
            assert_eq!(
                item::read(tx, page["id"].as_str().unwrap(), true)?,
                Some(page.clone())
            );
            // The edge file's edges arrive beside the page, which is unchanged.
            assert_eq!(
                crate::store::edges::tags_of(tx, page["id"].as_str().unwrap())?,
                [TAG]
            );
            assert_eq!(
                tx.query_row::<String, _, _>(
                    "SELECT json_array(a.day,e.uuid,a.words_added,a.words_deleted,a.editing_events,a.tasks_completed)
                     FROM activity_daily a JOIN entity e ON e.id=a.page_id",
                    [],
                    |row| row.get(0)
                )?,
                json!(["2026-11-08", page["id"], 12, 3, 2, 1]).to_string()
            );
            assert_eq!(
                tx.query_row::<i64, _, _>("SELECT count(*) FROM activity_pending", [], |row| row
                    .get(0))?,
                0
            );
            assert_eq!(
                tx.query_row::<i64, _, _>("SELECT count(*) FROM dirty_path", [], |row| row.get(0))?,
                7
            );
            // All notes, Today and Writing are indexed by title, as the page
            // is, and Today's section heading as its text.
            assert_eq!(
                tx.query_row::<i64, _, _>("SELECT count(*) FROM item_fts", [], |row| row.get(0))?,
                8
            );
            Ok(())
        })
        .unwrap();
    assert!(destination.join("history.git").is_dir());
    assert!(!destination.join("items").exists());
    assert_eq!(phases.last().map(String::as_str), Some("Ready"));
}

#[test]
fn import_rejects_a_malformed_edge_file() {
    let (source, page, _) = source();
    std::fs::write(
        edge_file(source.path(), &page),
        format!(
            "{}	{}
",
            page["id"].as_str().unwrap(),
            TAG.to_uppercase()
        ),
    )
    .unwrap();
    let parent = tempfile::tempdir().unwrap();
    let destination = parent.path().join("local");
    let error = import(
        &Folder::open(source.path()).unwrap(),
        &destination,
        |_, _, _| {},
    )
    .unwrap_err();
    assert!(error.to_string().contains("lowercase item IDs"), "{error}");
    assert!(!destination.exists());
}

#[test]
fn failed_import_never_publishes_a_project() {
    let (source, _, mut config) = source();
    config["startPage"] = json!({"kind": "dashboard", "id": Uuid::now_v7().to_string()});
    std::fs::write(
        source.path().join("bluink.json"),
        serde_json::to_vec(&config).unwrap(),
    )
    .unwrap();
    // A start page that has gone is fine; a project without All notes is not.
    let items = source.path().join("items");
    for bucket in std::fs::read_dir(&items).unwrap() {
        for file in std::fs::read_dir(bucket.unwrap().path()).unwrap() {
            let path = file.unwrap().path();
            let item: Value = serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
            if item["content"]["builtin"] == "all_notes" {
                std::fs::remove_file(path).unwrap();
            }
        }
    }
    let parent = tempfile::tempdir().unwrap();
    let destination = parent.path().join("local");
    assert!(
        import(
            &Folder::open(source.path()).unwrap(),
            &destination,
            |_, _, _| {}
        )
        .is_err()
    );
    assert!(!destination.exists());
    assert_eq!(std::fs::read_dir(parent.path()).unwrap().count(), 0);
}

#[test]
fn import_resolves_existing_and_missing_reference_targets() {
    let (source, target, _) = source();
    let target = target["id"].as_str().unwrap();
    let missing = Uuid::now_v7().to_string();
    let link = |id| json!({"type":"text","text":"Link","marks":[{"type":"link","attrs":{"href":format!("/?note={id}")}}]});
    let page = assemble_item(
        &json!({
            "meta":{"type":"page","title":"References"},
            "content":{"document":{"type":"doc","content":[
                {"type":"paragraph","attrs":{"id":"paragraph-1"},"content":[link(target),link(missing.as_str())]}
            ]}}
        }),
        None,
        "UTC",
    ).unwrap();
    let id = page["id"].as_str().unwrap();
    let path = ItemId::try_from(id).unwrap().path(source.path());
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, serde_json::to_vec(&page).unwrap()).unwrap();
    let parent = tempfile::tempdir().unwrap();
    let destination = parent.path().join("local");
    import(
        &Folder::open(source.path()).unwrap(),
        &destination,
        |_, _, _| {},
    )
    .unwrap();
    Store::open(&destination)
        .unwrap()
        .read(|tx| {
            let mut lookup = tx.prepare(
                "SELECT target_item.id IS NOT NULL
             FROM item source JOIN relation r ON r.source_id=source.id AND r.kind='reference'
             JOIN entity target ON target.id=r.target_id
             LEFT JOIN item target_item ON target_item.id=target.id
             WHERE source.uuid=?1 AND target.uuid=?2",
            )?;
            assert!(lookup.query_row([id, target], |row| row.get::<_, bool>(0))?);
            assert!(!lookup.query_row([id, &missing], |row| row.get::<_, bool>(0))?);
            Ok(())
        })
        .unwrap();
}

#[test]
fn export_includes_uncheckpointed_assets_and_rejects_corruption_before_publication() {
    let (source, page, config) = source();
    let owner = ItemId::try_from(page["id"].as_str().unwrap()).unwrap();
    let directory = owner.asset_directory(source.path());
    std::fs::create_dir_all(&directory).unwrap();
    std::fs::write(directory.join("cover.png"), b"cover bytes").unwrap();
    let root = tempfile::tempdir().unwrap();
    let local = root.path().join("local");
    import(&Folder::open(source.path()).unwrap(), &local, |_, _, _| {}).unwrap();
    let store = Store::open(&local).unwrap();
    let destination = root.path().join("portable");
    super::export(&store, &destination).unwrap();
    assert_eq!(
        serde_json::from_slice::<Value>(&std::fs::read(destination.join("bluink.json")).unwrap())
            .unwrap(),
        config
    );
    assert_eq!(
        std::fs::read(owner.path(&destination)).unwrap(),
        crate::domain::project::canonical_json::to_vec(&page).unwrap()
    );
    assert_eq!(
        std::fs::read(owner.asset_directory(&destination).join("cover.png")).unwrap(),
        b"cover bytes"
    );
    assert_eq!(
        std::fs::read_to_string(edge_file(&destination, &page)).unwrap(),
        format!(
            "{}	{TAG}
",
            page["id"].as_str().unwrap()
        )
    );
    assert!(!destination.join(crate::store::DATABASE_NAME).exists());
    assert!(!destination.join("history.git").exists());
    assert!(super::export(&store, &destination).is_err());
    let oid = store
        .read(|tx| Ok(tx.query_row::<String, _, _>("SELECT oid FROM asset", [], |row| row.get(0))?))
        .unwrap();
    let path = crate::versioning::checkpoints::available_asset_path(&local, &oid, 11).unwrap();
    std::fs::write(path, b"wrong bytes").unwrap();
    let incomplete = root.path().join("incomplete");
    assert!(super::export(&store, &incomplete).is_err());
    assert!(!incomplete.exists());
    assert!(!store.read(crate::store::maintenance::protected).unwrap());
}

#[test]
fn first_creation_publishes_all_notes_and_its_home_and_reopens_same_database() {
    let parent = tempfile::tempdir().unwrap();
    let root = parent.path().join("local");
    let template: Value = serde_json::from_slice(
        &std::fs::read(
            std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("resources/workspace-starter.json"),
        )
        .unwrap(),
    )
    .unwrap();
    let (store, config) = project::open_or_create(&root, "UTC", &template).unwrap();
    store
        .read(|tx| {
            let today = item::read(tx, config["startPage"]["id"].as_str().unwrap(), true)?.unwrap();
            assert_eq!(today["meta"]["type"], "dashboard");
            assert_eq!(today["meta"]["title"], "Today");
            let all_notes = crate::store::folders::require_all_notes(tx)?;
            assert_eq!(today["content"]["folderId"], all_notes.as_str());
            assert_eq!(
                serde_json::to_value(crate::store::dashboards::start_page(tx, &config)?)?,
                config["startPage"]
            );
            assert!(
                tx.query_row::<i64, _, _>(
                    "SELECT count(*) FROM field_definition WHERE declaration_id IS NOT NULL",
                    [],
                    |row| row.get(0)
                )? > 0
            );
            Ok(())
        })
        .unwrap();
    let (second, reopened) = project::open_or_create(&root, "UTC", &template).unwrap();
    assert_eq!(config, reopened);
    assert!(std::sync::Arc::ptr_eq(&store, &second));
}
