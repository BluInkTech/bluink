// SPDX-License-Identifier: MPL-2.0
use super::*;
use crate::versioning::test_support;

#[test]
fn scoped_archive_restores_owned_assets_and_only_current_active_children() {
    let temporary = tempfile::tempdir().unwrap();
    let root = temporary.path().join("project");
    test_support::create(&root, "UTC").unwrap();
    let store = History::register(&root, temporary.path().join("user").to_str()).unwrap();
    store.initialize().unwrap();
    let save = |value, previous| {
        test_support::save(&root, value, previous, "2026-11-01").unwrap()["item"].clone()
    };
    let archived = save(
        json!({"meta":{"type":"page","state":"archived","title":"Original"},"content":{"document":{"type":"doc","content":[{"type":"paragraph"}]}}}),
        None,
    );
    let id = archived["id"].as_str().unwrap();
    test_support::asset(&root, id, "cover.png", b"old cover").unwrap();
    let first = store.checkpoint().unwrap().head.unwrap();
    save(
        json!({"id":id,"meta":{"state":"active"}}),
        archived["revision"].as_str(),
    );
    let other = save(
        json!({"meta":{"type":"page","title":"Another page"},"content":{"document":{"type":"doc","content":[{"type":"paragraph"}]}}}),
        None,
    );
    let task = |owner: &Value| {
        save(
            json!({"meta":{"type":"task","title":"Review"},"content":{"text":"Review","noteId":owner["id"]}}),
            None,
        )
    };
    let owned = task(&archived);
    let unrelated = task(&other);
    test_support::asset(&root, id, "cover.png", b"new cover").unwrap();
    test_support::asset(
        &root,
        other["id"].as_str().unwrap(),
        "cover.png",
        b"other cover",
    )
    .unwrap();
    let preview = store
        .preview_restore(&HistoryPreviewRequest {
            commit_id: first.clone(),
            item_id: Some(id.into()),
        })
        .unwrap();
    assert_eq!(preview.archived_tasks, vec![owned["id"].as_str().unwrap()]);
    assert_eq!(preview.changed_assets, 1);
    store
        .apply_restore(&HistoryRestoreRequest {
            commit_id: first,
            item_id: Some(id.into()),
            expected_head: preview.expected_head,
            expected_generation: preview.expected_generation,
        })
        .unwrap();
    for (item, state) in [(&owned, "archived"), (&unrelated, "active")] {
        assert_eq!(
            test_support::read(&root, item["id"].as_str().unwrap())
                .unwrap()
                .unwrap()["meta"]["state"],
            state
        );
    }
    assert_eq!(
        std::fs::read(test_support::asset_file(&root, id, "cover.png").unwrap()).unwrap(),
        b"old cover"
    );
    assert_eq!(
        std::fs::read(
            test_support::asset_file(&root, other["id"].as_str().unwrap(), "cover.png").unwrap()
        )
        .unwrap(),
        b"other cover"
    );
}

#[test]
fn scoped_preview_checks_restored_references_without_decoding_unrelated_blobs() {
    let temporary = tempfile::tempdir().unwrap();
    let root = temporary.path().join("project");
    test_support::create(&root, "UTC").unwrap();
    let store = History::register(&root, temporary.path().join("user").to_str()).unwrap();
    store.initialize().unwrap();
    let page=test_support::save(&root,json!({"meta":{"type":"page"},"content":{"document":{"type":"doc","content":[{"type":"paragraph"}]}}}),None,"2026-11-01").unwrap()["item"].clone();
    let id = page["id"].as_str().unwrap();
    let head = Oid::from_str(&store.checkpoint().unwrap().head.unwrap()).unwrap();
    let repo = crate::versioning::checkpoints::open(&root).unwrap();
    let generation = store.generation().unwrap();
    let path = |id: &str| {
        ItemId::try_from(id)
            .unwrap()
            .path(Path::new(""))
            .to_string_lossy()
            .replace('\\', "/")
    };
    let other = uuid::Uuid::now_v7().to_string();
    let historical = |replacement: &Value| {
        let files = BTreeMap::from([
            (
                path(&other),
                Some(repo.blob(b"unrelated invalid JSON").unwrap()),
            ),
            (
                path(id),
                Some(
                    repo.blob(&project::canonical_json::to_vec(replacement).unwrap())
                        .unwrap(),
                ),
            ),
        ]);
        let tree = repository::changed_tree(&repo, Some(head), &files).unwrap();
        store
            .commit(&repo, Some(head), tree, "Historical test")
            .unwrap()
    };
    let selected = historical(&page);
    scoped::destination(&store, &repo, head, selected, generation, id).unwrap();
    assert!(scoped::destination(&store, &repo, head, selected, -1, id).is_err());
    let mut invalid = page.clone();
    invalid["meta"]["priority"] = json!("high");
    let error =
        scoped::destination(&store, &repo, head, historical(&invalid), generation, id).unwrap_err();
    assert!(error.to_string().contains("number"), "{error}");
}

#[test]
fn restore_creates_fresh_revision_and_retains_superseded_content() {
    let temporary = tempfile::tempdir().unwrap();
    let root = temporary.path().join("project");
    test_support::create(&root, "UTC").unwrap();
    let store = History::register(&root, temporary.path().join("user").to_str()).unwrap();
    store.initialize().unwrap();
    let original=test_support::save(&root,json!({"meta":{"type":"page","title":"Original"},"content":{"document":{"type":"doc","content":[{"type":"paragraph","content":[{"type":"text","text":"First draft"}]}]}}}),None,"2026-11-01").unwrap()["item"].clone();
    let head = store.checkpoint().unwrap().head.unwrap();
    let changed = test_support::save(
        &root,
        json!({"id":original["id"],"meta":{"title":"Changed"}}),
        original["revision"].as_str(),
        "2026-11-01",
    )
    .unwrap()["item"]
        .clone();
    let preview = store
        .preview_restore(&HistoryPreviewRequest {
            commit_id: head.clone(),
            item_id: Some(original["id"].as_str().unwrap().into()),
        })
        .unwrap();
    store
        .apply_restore(&HistoryRestoreRequest {
            commit_id: head,
            item_id: preview.item_id,
            expected_head: preview.expected_head,
            expected_generation: preview.expected_generation,
        })
        .unwrap();
    let current = test_support::read(&root, original["id"].as_str().unwrap())
        .unwrap()
        .unwrap();
    assert_eq!(current["meta"]["title"], "Original");
    assert_eq!(current["content"], original["content"]);
    assert_ne!(current["revision"], original["revision"]);
    assert_ne!(current["revision"], changed["revision"]);
    // The superseded save stays provable for an editor still holding it.
    store
        .canonical()
        .unwrap()
        .read(|tx| {
            let header =
                crate::store::item::read_header(tx, changed["id"].as_str().unwrap())?.unwrap();
            assert!(crate::store::item::base_matches(
                tx,
                header.id,
                changed["revision"].as_str().unwrap(),
                &changed
            )?);
            Ok(())
        })
        .unwrap();
    assert!(!store.status().unwrap().dirty);
    assert!(!root.join("items").exists());
    let history = store
        .history(&crate::versioning::model::HistoryRequest {
            item_id: Some(original["id"].as_str().unwrap().into()),
            before: None,
            limit: None,
        })
        .unwrap();
    assert_eq!(
        history.entries[0].kind,
        crate::versioning::model::CommitKind::Restore
    );
}

#[test]
fn saves_after_preview_are_preserved_and_require_a_new_preview() {
    let temporary = tempfile::tempdir().unwrap();
    let root = temporary.path().join("project");
    test_support::create(&root, "UTC").unwrap();
    let store = History::register(&root, temporary.path().join("user").to_str()).unwrap();
    store.initialize().unwrap();
    let original=test_support::save(&root,json!({"meta":{"type":"page","title":"Original"},"content":{"document":{"type":"doc","content":[{"type":"paragraph"}]}}}),None,"2026-11-01").unwrap()["item"].clone();
    let head = store.checkpoint().unwrap().head.unwrap();
    let preview = store
        .preview_restore(&HistoryPreviewRequest {
            commit_id: head.clone(),
            item_id: Some(original["id"].as_str().unwrap().into()),
        })
        .unwrap();
    let changed = test_support::save(
        &root,
        json!({"id":original["id"],"meta":{"title":"Keep this save"}}),
        original["revision"].as_str(),
        "2026-11-01",
    )
    .unwrap()["item"]
        .clone();
    assert!(
        store
            .apply_restore(&HistoryRestoreRequest {
                commit_id: head,
                item_id: preview.item_id,
                expected_head: preview.expected_head,
                expected_generation: preview.expected_generation
            })
            .is_err()
    );
    assert_eq!(
        test_support::read(&root, changed["id"].as_str().unwrap())
            .unwrap()
            .unwrap(),
        changed
    );
}

#[test]
fn restore_cannot_remove_or_reopen_current_decisions() {
    use crate::domain::merge::{
        decisions::{Proposal, prepare},
        item::merge_item,
        model::{Context, Source},
    };
    let temporary = tempfile::tempdir().unwrap();
    let root = temporary.path().join("project");
    test_support::create(&root, "UTC").unwrap();
    let store = History::register(&root, temporary.path().join("user").to_str()).unwrap();
    store.initialize().unwrap();
    let repo = crate::versioning::checkpoints::open(&store.root).unwrap();
    let head = repository::head(&repo).unwrap().unwrap();
    let historical = repository::files(&repo, head).unwrap();
    let id = uuid::Uuid::now_v7().to_string();
    let base = crate::store::commands::assemble_item(&json!({"id":id,"meta":{"type":"page","title":"Base"},"content":{"document":{"type":"doc","content":[{"type":"paragraph"}]}}}), None, "UTC").unwrap();
    let mut left = base.clone();
    left["meta"]["title"] = json!("First");
    let mut right = base.clone();
    right["meta"]["title"] = json!("Second");
    let context = Context {
        target: id,
        base_epoch: "commit:base".into(),
        left: Source::Commit {
            id: "a".into(),
            committer_time: 1,
            device: Some("00000000-0000-7000-8000-000000000001".into()),
        },
        right: Source::Commit {
            id: "b".into(),
            committer_time: 2,
            device: Some("00000000-0000-7000-8000-000000000002".into()),
        },
    };
    let merged = merge_item(&context, Some(&base), Some(&left), Some(&right)).unwrap();
    let open = crate::store::commands::with_authoring_values(|values| {
        prepare(
            Proposal::Item(Box::new(merged.decisions.into_iter().next().unwrap())),
            None,
            "UTC",
            values,
        )
    })
    .unwrap();
    let mut resolved = open.clone();
    resolved["content"]["resolution"] = json!({"selection":"first","resolved_at":"2026-10-31T12:00:00.000Z","device":"00000000-0000-7000-8000-000000000001"});
    let identity = ItemId::try_from(open["id"].as_str().unwrap()).unwrap();
    let path = format!(
        "items/{}/{}.json",
        identity.bucket(),
        open["id"].as_str().unwrap()
    );
    let mut current = historical.clone();
    current.insert(
        path.clone(),
        repo.blob(&project::canonical_json::to_vec(&resolved).unwrap())
            .unwrap(),
    );
    assert!(
        validate_target(&repo, &historical, &current)
            .unwrap_err()
            .to_string()
            .contains("decision")
    );
    let mut reopened = historical;
    reopened.insert(
        path,
        repo.blob(&project::canonical_json::to_vec(&open).unwrap())
            .unwrap(),
    );
    assert!(
        validate_target(&repo, &reopened, &current)
            .unwrap_err()
            .to_string()
            .contains("decision")
    );
    validate_target(&repo, &current, &current).unwrap();
}

#[test]
fn incremental_validation_checks_changes_and_dependents_of_changed_targets() {
    let temporary = tempfile::tempdir().unwrap();
    let root = temporary.path().join("project");
    test_support::create(&root, "UTC").unwrap();
    let store = History::register(&root, temporary.path().join("user").to_str()).unwrap();
    store.initialize().unwrap();
    let save =
        |value| test_support::save(&root, value, None, "2026-11-01").unwrap()["item"].clone();
    let page = save(
        json!({"meta":{"type":"page"},"content":{"document":{"type":"doc","content":[{"type":"paragraph"}]}}}),
    );
    save(
        json!({"meta":{"type":"task","title":"Review"},"content":{"text":"Review","noteId":page["id"]}}),
    );
    let head = Oid::from_str(&store.checkpoint().unwrap().head.unwrap()).unwrap();
    let repo = crate::versioning::checkpoints::open(&root).unwrap();
    let base = repository::files(&repo, head).unwrap();
    let path = |id: &str| {
        ItemId::try_from(id)
            .unwrap()
            .path(Path::new(""))
            .to_string_lossy()
            .replace('\\', "/")
    };
    let with = |files: &BTreeMap<String, Oid>, value: &Value| {
        let mut files = files.clone();
        files.insert(
            path(value["id"].as_str().unwrap()),
            repo.blob(&project::canonical_json::to_vec(value).unwrap())
                .unwrap(),
        );
        files
    };
    // An accepted base is trusted: an unchanged item is never decoded again.
    let mut accepted = base.clone();
    accepted.insert(
        path(&uuid::Uuid::now_v7().to_string()),
        repo.blob(b"unchanged invalid JSON").unwrap(),
    );
    let mut edited = page.clone();
    edited["meta"]["title"] = json!("Edited");
    validate_changes(&repo, &with(&accepted, &edited), &accepted).unwrap();
    // A changed item's own references are checked.
    let mut mistyped = page.clone();
    mistyped["meta"]["priority"] = json!("high");
    let error = validate_changes(&repo, &with(&base, &mistyped), &base).unwrap_err();
    assert!(error.to_string().contains("number"), "{error}");
    // Archiving the owner rechecks its unchanged active task.
    let mut archived = page;
    archived["meta"]["state"] = json!("archived");
    assert!(validate_changes(&repo, &with(&base, &archived), &base).is_err());
    drop(repo);
    store.stop().unwrap();
}

#[test]
fn page_restore_keeps_current_tags_and_project_restore_returns_old_ones() {
    let temporary = tempfile::tempdir().unwrap();
    let root = temporary.path().join("project");
    test_support::create(&root, "UTC").unwrap();
    let store = History::register(&root, temporary.path().join("user").to_str()).unwrap();
    store.initialize().unwrap();
    let canonical = crate::store::Store::shared(&root).unwrap();
    let [old, new] = ["Old", "New"].map(|name| {
        crate::application::catalogue_writes::create_tag(&canonical, name)
            .unwrap()
            .id
    });
    let page = test_support::save(
        &root,
        json!({"meta":{"type":"page","title":"Original"},"content":{"document":{"type":"doc","content":[{"type":"paragraph"}]}}}),
        None,
        "2026-11-01",
    )
    .unwrap()["item"]
        .clone();
    let id = page["id"].as_str().unwrap().to_owned();
    let tags = |id: &str| {
        canonical
            .read(|tx| crate::store::edges::tags_of(tx, id))
            .unwrap()
    };
    crate::store::edges::set_item_tags(&canonical, &id, vec![old.clone()]).unwrap();
    let first = store.checkpoint().unwrap().head.unwrap();
    test_support::save(
        &root,
        json!({"id":id,"meta":{"title":"Changed"}}),
        page["revision"].as_str(),
        "2026-11-01",
    )
    .unwrap();
    crate::store::edges::set_item_tags(&canonical, &id, vec![new.clone()]).unwrap();
    let restore = |item_id: Option<String>| {
        let preview = store
            .preview_restore(&HistoryPreviewRequest {
                commit_id: first.clone(),
                item_id: item_id.clone(),
            })
            .unwrap();
        store
            .apply_restore(&HistoryRestoreRequest {
                commit_id: first.clone(),
                item_id,
                expected_head: preview.expected_head,
                expected_generation: preview.expected_generation,
            })
            .unwrap();
    };
    // History restores a page's content only; its tags stay as they are now.
    restore(Some(id.clone()));
    assert_eq!(
        test_support::read(&root, &id).unwrap().unwrap()["meta"]["title"],
        "Original"
    );
    assert_eq!(tags(&id), [new]);
    // Restoring the project restores everything, edge files included.
    restore(None);
    assert_eq!(tags(&id), [old]);
    drop(canonical);
    store.stop().unwrap();
    drop(store);
    temporary.close().unwrap();
}

#[test]
fn incoming_trees_with_malformed_edge_files_are_rejected() {
    let temporary = tempfile::tempdir().unwrap();
    let root = temporary.path().join("project");
    test_support::create(&root, "UTC").unwrap();
    let store = History::register(&root, temporary.path().join("user").to_str()).unwrap();
    store.initialize().unwrap();
    let head = store.checkpoint().unwrap().head.unwrap();
    let repo = super::super::checkpoints::open(&root).unwrap();
    let head = Oid::from_str(&head).unwrap();
    let source = "01a0e2a0-0000-7000-8000-000000000001";
    let path =
        project::edge_files::path_for(project::edge_files::TAG, &ItemId::try_from(source).unwrap());
    for content in [
        format!("{source}\tNOT-A-TAG\n"),
        format!("{source}\t{source}"),
        String::new(),
    ] {
        let blob = repo.blob(content.as_bytes()).unwrap();
        let tree = repository::changed_tree(
            &repo,
            Some(head),
            &BTreeMap::from([(path.clone(), Some(blob))]),
        )
        .unwrap();
        let files = repository::files(&repo, head).unwrap();
        let mut incoming = files.clone();
        incoming.insert(path.clone(), blob);
        assert!(
            validate_changes(&repo, &incoming, &files).is_err(),
            "{content:?}"
        );
        let signature = git2::Signature::now("Fixture", "fixture@example.invalid").unwrap();
        let parent = repo.find_commit(head).unwrap();
        let commit = repo
            .commit(
                None,
                &signature,
                &signature,
                "Malformed",
                &repo.find_tree(tree).unwrap(),
                &[&parent],
            )
            .unwrap();
        let error = super::super::checkpoints::delta::prepare(&root, &repo, head, commit)
            .err()
            .unwrap();
        assert!(error.to_string().contains("relations/tag/"), "{error}");
    }
    drop(repo);
    store.stop().unwrap();
    drop(store);
    temporary.close().unwrap();
}

#[test]
#[ignore = "times clone validation of the local generated demo"]
fn time_validate_complete_on_the_demo() {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../demo-data-generator/output/project.git");
    let repo = Repository::open_bare(path).unwrap();
    let head = repo
        .refname_to_id(crate::versioning::repository::BRANCH)
        .unwrap();
    let mut clock = std::time::Instant::now();
    let mut lap = |name: &str| {
        eprintln!("{name}: {:.1} s", clock.elapsed().as_secs_f64());
        clock = std::time::Instant::now();
    };
    let files = crate::versioning::repository::files(&repo, head).unwrap();
    lap("files");
    validate_complete(&repo, &files).unwrap();
    lap("validate_complete");
}
