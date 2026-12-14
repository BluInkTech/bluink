// SPDX-License-Identifier: MPL-2.0
// Copyright (c) 2023–2026 BluInk
use super::*;
use serde_json::{Value, json};
use std::{path::PathBuf, sync::Arc};

struct Pair {
    temp: tempfile::TempDir,
    first: Arc<History>,
    second: Arc<History>,
    origin: PathBuf,
}
fn sync(store: &History) {
    let prepared = store.prepare_sync().unwrap();
    store.apply_sync(&prepared).unwrap();
    store.push_sync(&prepared).unwrap();
    assert!(store.finish_sync(None).unwrap().error.is_none());
}
fn page(store: &History, text: &str) -> Value {
    crate::versioning::test_support::save(&store.root,json!({"meta":{"type":"page","title":text},"content":{"document":{"type":"doc","content":[{"type":"paragraph","content":[{"type":"text","text":text}]}]}}}),None,"2026-10-31").unwrap()["item"].clone()
}
fn load(store: &History, id: &str) -> Value {
    crate::versioning::test_support::read(&store.root, id)
        .unwrap()
        .unwrap()
}
impl Pair {
    fn new() -> Self {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().join("first");
        crate::versioning::test_support::create(&root, "UTC").unwrap();
        let first = History::register(&root, temp.path().join("user1").to_str()).unwrap();
        first.initialize().unwrap();
        let origin = temp.path().join("origin.git");
        first
            .configure_sync(&model::ConfigureSync {
                access: None,
                origin: Some(origin.to_string_lossy().into_owned()),
                create: Some(true),
            })
            .unwrap();
        sync(&first);
        let second_root = temp.path().join("second");
        first
            .clone_project(&model::CloneProject {
                access: None,
                origin: origin.to_string_lossy().into_owned(),
                destination: second_root.to_string_lossy().into_owned(),
            })
            .unwrap();
        let second = History::register(&second_root, temp.path().join("user2").to_str()).unwrap();
        second.initialize().unwrap();
        Self {
            temp,
            first,
            second,
            origin,
        }
    }
    fn close(self) {
        self.first.stop().unwrap();
        self.second.stop().unwrap();
        drop(self.first);
        drop(self.second);
        self.temp.close().unwrap();
    }
}

#[test]
fn a_named_version_at_an_already_synced_head_needs_publication() {
    let pair = Pair::new();
    assert_eq!(pair.second.sync_status().unwrap().state, "synced");
    let before = pair.second.status().unwrap().head;
    pair.second
        .named_version(&crate::versioning::model::NamedVersionRequest {
            request_id: uuid::Uuid::now_v7().to_string(),
            title: "Reviewed".into(),
            item_id: None,
        })
        .unwrap();
    assert_eq!(pair.second.status().unwrap().head, before);
    assert_eq!(pair.second.sync_status().unwrap().state, "checkpointed");
    sync(&pair.second);
    assert_eq!(pair.second.sync_status().unwrap().state, "synced");
    let generation = pair.second.generation().unwrap();
    sync(&pair.second);
    assert_eq!(
        pair.second.generation().unwrap(),
        generation,
        "An already-published tag is not another logical change"
    );
    pair.close();
}

#[test]
fn two_projects_converge_preserving_independent_edits_assets_and_named_versions() {
    let pair = Pair::new();
    let a = page(&pair.first, "One");
    let b = page(&pair.second, "Two");
    let id = a["id"].as_str().unwrap();
    crate::versioning::test_support::asset(&pair.first.root, id, "cover.png", b"image bytes")
        .unwrap();
    let version = pair
        .first
        .named_version(&crate::versioning::model::NamedVersionRequest {
            request_id: uuid::Uuid::now_v7().to_string(),
            title: "Draft".into(),
            item_id: Some(id.into()),
        })
        .unwrap();
    sync(&pair.first);
    sync(&pair.second);
    sync(&pair.first);
    assert_eq!(load(&pair.second, id), load(&pair.first, id));
    assert_eq!(load(&pair.first, b["id"].as_str().unwrap()), b);
    assert_eq!(
        std::fs::read(
            pair.second
                .historical_asset(&version.commit_id, id, "cover.png")
                .unwrap()
        )
        .unwrap(),
        b"image bytes"
    );
    assert_eq!(
        pair.first.status().unwrap().head,
        pair.second.status().unwrap().head
    );
    assert_eq!(pair.first.sync_status().unwrap().state, "synced");
    // Page History tells sessions of checkpoints from the merge that joined them.
    let entries = pair
        .first
        .history(&crate::versioning::model::HistoryRequest {
            item_id: None,
            before: None,
            limit: None,
        })
        .unwrap()
        .entries;
    assert_eq!(entries[0].kind, crate::versioning::model::CommitKind::Merge);
    assert!(entries[0].message.starts_with("Merged changes:"));
    assert!(
        entries
            .iter()
            .any(|entry| entry.kind == crate::versioning::model::CommitKind::Checkpoint)
    );
    assert!(entries.iter().all(|entry| entry.device.is_some()));
    pair.close();
}

#[test]
fn same_paragraph_conflict_survives_as_one_decision_and_one_visible_version() {
    let pair = Pair::new();
    let note = page(&pair.first, "Original");
    sync(&pair.first);
    sync(&pair.second);
    let id = note["id"].as_str().unwrap();
    for (store, text) in [(&pair.first, "First edit"), (&pair.second, "Second edit")] {
        let mut value = load(store, id);
        value["content"]["document"]["content"][0]["content"][0]["text"] = json!(text);
        crate::versioning::test_support::save(
            &store.root,
            value.clone(),
            value["revision"].as_str(),
            "2026-10-31",
        )
        .unwrap();
    }
    sync(&pair.first);
    sync(&pair.second);
    sync(&pair.first);
    assert_eq!(load(&pair.first, id), load(&pair.second, id));
    assert_eq!(decision_items(&pair.first).len(), 1);
    let repo = crate::versioning::checkpoints::open(&pair.first.root).unwrap();
    let files = repository::files(&repo, repository::head(&repo).unwrap().unwrap()).unwrap();
    let conflicts = files
        .iter()
        .filter(|(p, _)| p.starts_with("items/"))
        .map(|(_, oid)| serde_json::from_slice(repo.find_blob(*oid).unwrap().content()).unwrap())
        .filter(|v: &Value| v["meta"]["type"] == "conflict")
        .count();
    assert_eq!(conflicts, 1);
    drop(repo);
    pair.close();
}

#[test]
fn edits_after_preparation_reject_publication_without_overwrite() {
    let pair = Pair::new();
    let note = page(&pair.first, "Remote");
    sync(&pair.first);
    let prepared = pair.second.prepare_sync().unwrap();
    let local = page(&pair.second, "Typed while fetching");
    assert!(pair.second.apply_sync(&prepared).is_err());
    assert_eq!(load(&pair.second, local["id"].as_str().unwrap()), local);
    assert!(
        crate::versioning::test_support::read(&pair.second.root, note["id"].as_str().unwrap())
            .unwrap()
            .is_none()
    );
    sync(&pair.second);
    sync(&pair.first);
    assert_eq!(load(&pair.first, local["id"].as_str().unwrap()), local);
    pair.close();
}

#[test]
fn disconnect_keeps_history_and_unrelated_origin_is_rejected() {
    let pair = Pair::new();
    let before = pair.first.status().unwrap().head;
    pair.first
        .configure_sync(&model::ConfigureSync {
            access: None,
            origin: None,
            create: Some(false),
        })
        .unwrap();
    assert_eq!(pair.first.sync_status().unwrap().state, "local_only");
    assert_eq!(pair.first.status().unwrap().head, before);
    let unrelated = pair.temp.path().join("unrelated");
    crate::versioning::test_support::create(&unrelated, "UTC").unwrap();
    let store = History::register(&unrelated, pair.temp.path().join("user3").to_str()).unwrap();
    store.initialize().unwrap();
    let origin = pair.origin.to_string_lossy().into_owned();
    let refused = store
        .configure_sync(&model::ConfigureSync {
            access: None,
            origin: Some(origin.clone()),
            create: Some(false),
        })
        .unwrap_err()
        .to_string();
    // Another project is joined from the command line, which the refusal names.
    assert!(
        refused.contains(&format!("bluink sync clone \"{origin}\" <new folder>")),
        "{refused}"
    );
    assert!(store.sync_status().unwrap().origin.is_none());
    drop(store);
    pair.close();
}

fn decision_items(store: &History) -> Vec<Value> {
    let repo = crate::versioning::checkpoints::open(&store.root).unwrap();
    let files = repository::files(&repo, repository::head(&repo).unwrap().unwrap()).unwrap();
    files
        .iter()
        .filter(|(path, _)| path.starts_with("items/"))
        .map(|(_, oid)| serde_json::from_slice(repo.find_blob(*oid).unwrap().content()).unwrap())
        .filter(|value: &Value| value["meta"]["type"] == "conflict")
        .collect()
}

#[test]
fn attachment_choices_reject_stale_preview_and_keep_both_bytes() {
    use crate::domain::merge::decisions::Selection;
    let pair = Pair::new();
    let note = page(&pair.first, "Illustrated");
    let id = note["id"].as_str().unwrap();
    crate::versioning::test_support::asset(&pair.first.root, id, "cover.png", b"original").unwrap();
    sync(&pair.first);
    sync(&pair.second);
    crate::versioning::test_support::asset(&pair.first.root, id, "cover.png", b"first image")
        .unwrap();
    crate::versioning::test_support::asset(&pair.second.root, id, "cover.png", b"second image")
        .unwrap();
    sync(&pair.first);
    sync(&pair.second);
    let records = decision_items(&pair.second);
    assert_eq!(records.len(), 1);
    let decision = records[0]["id"].as_str().unwrap();
    let stale = pair.second.preview_file(decision).unwrap();
    page(&pair.second, "Newer writing");
    assert!(
        pair.second
            .prepare_file_choice(decision, &stale.expected, Selection::Both)
            .is_err()
    );
    let preview = pair.second.preview_file(decision).unwrap();
    assert!(preview.allowed.contains(&Selection::Both));
    let (prepared, _, _) = pair
        .second
        .prepare_file_choice(decision, &preview.expected, Selection::Both)
        .unwrap();
    pair.second.apply_sync(&prepared).unwrap();
    sync(&pair.second);
    sync(&pair.first);
    let names=pair.first.canonical().unwrap().read(|tx|{
        let mut statement=tx.prepare("SELECT p.path FROM asset_path p JOIN entity e ON e.id=p.owner_id WHERE e.uuid=?1 ORDER BY p.path")?;
        Ok(statement.query_map([id],|row|row.get::<_,String>(0))?.collect::<rusqlite::Result<Vec<_>>>()?)
    }).unwrap();
    let mut bytes: Vec<_> = names
        .iter()
        .map(|path| {
            std::fs::read(
                crate::versioning::test_support::asset_file(
                    &pair.first.root,
                    id,
                    path.rsplit('/').next().unwrap(),
                )
                .unwrap(),
            )
            .unwrap()
        })
        .collect();
    bytes.sort();
    assert_eq!(
        bytes,
        vec![b"first image".to_vec(), b"second image".to_vec()]
    );
    assert!(!decision_items(&pair.first)[0]["content"]["resolution"].is_null());
    pair.close();
}

#[test]
fn rewritten_origin_stops_and_preserves_accepted_history() {
    let pair = Pair::new();
    let initial = pair.first.status().unwrap().head.unwrap();
    let note = page(&pair.first, "Do not lose this");
    sync(&pair.first);
    let head = pair.first.status().unwrap().head.unwrap();
    let remote = Repository::open_bare(&pair.origin).unwrap();
    remote
        .reference(
            "refs/heads/main",
            Oid::from_str(&initial).unwrap(),
            true,
            "Simulated external reset",
        )
        .unwrap();
    drop(remote);
    assert!(
        pair.first
            .prepare_sync()
            .err()
            .unwrap()
            .to_string()
            .contains("rewritten")
    );
    assert_eq!(
        pair.first.status().unwrap().head.as_deref(),
        Some(head.as_str())
    );
    assert_eq!(load(&pair.first, note["id"].as_str().unwrap()), note);
    let repo = crate::versioning::checkpoints::open(&pair.first.root).unwrap();
    assert_eq!(
        repo.refname_to_id(&format!("refs/bluink/recovery/{head}"))
            .unwrap()
            .to_string(),
        head
    );
    drop(repo);
    pair.close();
}

#[test]
fn historical_attachment_is_available_after_sync_offline() {
    let pair = Pair::new();
    let note = page(&pair.first, "With history");
    let id = note["id"].as_str().unwrap();
    crate::versioning::test_support::asset(&pair.first.root, id, "cover.png", b"old image")
        .unwrap();
    let old = pair.first.checkpoint().unwrap();
    crate::versioning::test_support::asset(&pair.first.root, id, "cover.png", b"new image")
        .unwrap();
    sync(&pair.first);
    sync(&pair.second);
    pair.second
        .configure_sync(&model::ConfigureSync {
            origin: None,
            create: None,
            access: None,
        })
        .unwrap();
    let file = pair
        .second
        .historical_asset(&old.head.unwrap(), id, "cover.png")
        .unwrap();
    assert_eq!(std::fs::read(file).unwrap(), b"old image");
    pair.close();
}

#[test]
fn a_lost_push_response_is_confirmed_after_another_device_advances_the_branch() {
    let pair = Pair::new();
    page(&pair.first, "Published before the response was lost");
    let head = Oid::from_str(&pair.first.checkpoint().unwrap().head.unwrap()).unwrap();
    let repo = crate::versioning::checkpoints::open(&pair.first.root).unwrap();
    let store = pair.first.canonical().unwrap();
    let origin = pair.origin.to_str().unwrap();
    let remote = transport::Remote::parse(origin).unwrap();
    publication::record(&store, origin, head, &BTreeMap::new()).unwrap();
    transport::push(
        &repo,
        &remote,
        &transport::Exchange::default(),
        head,
        &BTreeMap::new(),
    )
    .unwrap();
    assert_eq!(
        pair.first.sync_status().unwrap().state,
        "upload_unconfirmed"
    );
    sync(&pair.second);
    page(
        &pair.second,
        "Published after the first device lost the response",
    );
    sync(&pair.second);
    let prepared = pair.first.prepare_sync().unwrap();
    assert_ne!(prepared.remote_head, Some(head));
    assert!(
        store
            .read(|tx| Ok(
                !tx.query_row("SELECT EXISTS(SELECT 1 FROM push_run)", [], |row| row
                    .get::<_, bool>(0))?
            ))
            .unwrap()
    );
    drop(repo);
    drop(store);
    pair.close();
}

#[test]
fn rejected_push_retains_the_merge_and_intervening_saves_for_retry() {
    let pair = Pair::new();
    page(&pair.second, "Local draft");
    page(&pair.first, "Remote draft");
    sync(&pair.first);
    let merge = pair.second.prepare_sync().unwrap();
    pair.second.apply_sync(&merge).unwrap();
    let local = page(&pair.second, "Typed after accepting the merge");
    let remote = page(&pair.first, "Remote raced the push");
    sync(&pair.first);
    assert!(
        pair.second
            .push_sync(&merge)
            .unwrap_err()
            .to_string()
            .contains("Push rejected")
    );
    sync(&pair.second);
    sync(&pair.first);
    let repo = crate::versioning::checkpoints::open(&pair.first.root).unwrap();
    assert!(
        repo.graph_descendant_of(repository::head(&repo).unwrap().unwrap(), merge.candidate)
            .unwrap()
    );
    drop(repo);
    for (store, note) in [(&pair.first, local), (&pair.second, remote)] {
        assert_eq!(load(store, note["id"].as_str().unwrap()), note);
    }
    pair.close();
}

#[test]
fn independent_merges_stop_on_multiple_bases_with_both_histories_recoverable() {
    let pair = Pair::new();
    page(&pair.first, "A");
    sync(&pair.first);
    page(&pair.second, "B");
    pair.second.checkpoint().unwrap();
    let second = pair.second.prepare_sync().unwrap();
    let repo = crate::versioning::checkpoints::open(&pair.first.root).unwrap();
    // Deliver the other client's unpublished head to manufacture the two
    // simultaneous successful preparations without depending on wall time.
    repo.remote_anonymous(
        pair.second
            .root
            .join(crate::versioning::checkpoints::DIRECTORY)
            .to_str()
            .unwrap(),
    )
    .unwrap()
    .fetch(&["refs/heads/main:refs/bluink/test/other"], None, None)
    .unwrap();
    let mut first = pair.first.prepare_sync().unwrap();
    let (candidate, _) = pair
        .first
        .merge_heads(&repo, first.previous, second.previous)
        .unwrap();
    first.candidate = candidate;
    drop(repo);
    pair.first.apply_sync(&first).unwrap();
    pair.second.apply_sync(&second).unwrap();
    pair.second.push_sync(&second).unwrap();
    for _ in 0..2 {
        let error = pair.first.prepare_sync().err().unwrap();
        assert!(
            error.to_string().contains("unique common ancestor"),
            "{error}"
        );
    }
    let repo = crate::versioning::checkpoints::open(&pair.first.root).unwrap();
    for tip in [first.candidate, second.candidate] {
        assert_eq!(
            repo.refname_to_id(&format!("refs/bluink/recovery/{tip}"))
                .unwrap(),
            tip
        );
    }
    assert_eq!(repository::head(&repo).unwrap(), Some(first.candidate));
    drop(repo);
    pair.close();
}

#[test]
fn sync_acknowledges_canonical_rows_and_head_before_returning() {
    let pair = Pair::new();
    let note = page(&pair.first, "Recover this sync");
    sync(&pair.first);
    let next = pair.second.prepare_sync().unwrap();
    pair.second.apply_sync(&next).unwrap();
    let repo = crate::versioning::checkpoints::open(&pair.second.root).unwrap();
    assert_eq!(repository::head(&repo).unwrap(), Some(next.candidate));
    let (head, bookkeeping) = pair
        .second
        .canonical()
        .unwrap()
        .read(|tx| {
            // The applied delta is already in the candidate: no capture copies
            // its rows, and acknowledgement leaves no dirty path or operation.
            let rows = tx.query_row(
                "SELECT (SELECT count(*) FROM dirty_path)+(SELECT count(*) FROM git_operation)",
                [],
                |row| row.get::<_, i64>(0),
            )?;
            Ok((crate::store::git::expected_head(tx)?, rows))
        })
        .unwrap();
    assert_eq!(head, Some(next.candidate.to_string()));
    assert_eq!(bookkeeping, 0);
    assert_eq!(load(&pair.second, note["id"].as_str().unwrap()), note);
    // A sync that ends without pushing releases its prepared candidate.
    assert!(repo.find_reference("refs/bluink/pending/sync").is_ok());
    pair.second.finish_sync(None).unwrap();
    assert!(repo.find_reference("refs/bluink/pending/sync").is_err());
    drop(repo);
    pair.close();
}

/// Daily totals by day and page, and how many rows are not yet sealed.
fn statistics(store: &History) -> (Vec<Value>, i64) {
    store
        .canonical()
        .unwrap()
        .read(|tx| {
            let daily = tx
                .prepare(
                    "SELECT json_array(a.day,e.uuid,a.words_added,a.words_deleted,a.editing_events,a.tasks_completed)
                     FROM activity_daily a JOIN entity e ON e.id=a.page_id ORDER BY a.day,e.uuid",
                )?
                .query_map([], |row| row.get::<_, String>(0))?
                .map(|row| Ok(serde_json::from_str(&row?)?))
                .collect::<crate::store::Result<Vec<Value>>>()?;
            let pending =
                tx.query_row("SELECT count(*) FROM activity_pending", [], |row| row.get(0))?;
            Ok((daily, pending))
        })
        .unwrap()
}

fn stats_files(store: &History) -> usize {
    let repo = crate::versioning::checkpoints::open(&store.root).unwrap();
    let head = repository::head(&repo).unwrap().unwrap();
    repository::files(&repo, head)
        .unwrap()
        .keys()
        .filter(|path| path.starts_with("stats/"))
        .count()
}

#[test]
fn statistics_converge_through_checkpoints_and_survive_a_project_restore() {
    let pair = Pair::new();
    let before = pair.first.status().unwrap().head.unwrap();
    // Through the application's write, which counts the writing.
    let write = |store: &History, text: &str| {
        crate::application::item_writes::write_item_input(
            &store.root,
            json!({"meta":{"type":"page","title":text},"content":{"document":{"type":"doc","content":[{"type":"paragraph","content":[{"type":"text","text":text}]}]}}}),
            None,
            "2026-10-31",
        )
        .unwrap()["item"]
            .clone()
    };
    let first = write(&pair.first, "Written on the first device");
    let second = write(&pair.second, "Written on the second");
    assert_eq!(statistics(&pair.first).1, 1);
    sync(&pair.first);
    sync(&pair.second);
    sync(&pair.first);
    let (converged, pending) = statistics(&pair.first);
    assert_eq!(pending, 0);
    assert_eq!(statistics(&pair.second), (converged.clone(), 0));
    let mut expected = vec![
        json!(["2026-10-31", first["id"], 5, 0, 1, 0]),
        json!(["2026-10-31", second["id"], 4, 0, 1, 0]),
    ];
    expected.sort_by(|a, b| a[1].as_str().cmp(&b[1].as_str()));
    assert_eq!(converged, expected);
    assert_eq!(stats_files(&pair.first), 2);
    // Syncing what both already hold adds nothing.
    sync(&pair.second);
    sync(&pair.first);
    assert_eq!(statistics(&pair.first).0, converged);
    assert_eq!(stats_files(&pair.second), 2);
    // Restoring the project to before any writing returns its content, not
    // the record of the writing.
    let preview = pair
        .first
        .preview_restore(&crate::versioning::model::HistoryPreviewRequest {
            commit_id: before.clone(),
            item_id: None,
        })
        .unwrap();
    assert!(!preview.changed_settings);
    pair.first
        .apply_restore(&crate::versioning::model::HistoryRestoreRequest {
            commit_id: before,
            item_id: None,
            expected_head: preview.expected_head,
            expected_generation: preview.expected_generation,
        })
        .unwrap();
    assert!(
        crate::versioning::test_support::read(&pair.first.root, first["id"].as_str().unwrap())
            .unwrap()
            .is_none_or(|item| item["meta"]["state"] != "active")
    );
    assert_eq!(statistics(&pair.first), (converged, 0));
    assert_eq!(stats_files(&pair.first), 2);
    pair.close();
}

fn tags_of(store: &History, id: &str) -> Vec<String> {
    crate::store::Store::shared(&store.root)
        .unwrap()
        .read(|tx| crate::store::edges::tags_of(tx, id))
        .unwrap()
}

fn set_tags(store: &History, id: &str, tags: &[&String]) {
    let store = crate::store::Store::shared(&store.root).unwrap();
    crate::store::edges::set_item_tags(&store, id, tags.iter().map(|tag| (*tag).clone()).collect())
        .unwrap();
}

#[test]
fn tag_edges_merge_as_sets_without_decisions_and_leave_deleted_notes() {
    let pair = Pair::new();
    let first = crate::store::Store::shared(&pair.first.root).unwrap();
    let [a, b, c, d] = ["Alpha", "Beta", "Gamma", "Delta"].map(|name| {
        crate::application::catalogue_writes::create_tag(&first, name)
            .unwrap()
            .id
    });
    let note = page(&pair.first, "Shared note")["id"]
        .as_str()
        .unwrap()
        .to_owned();
    let doomed = page(&pair.first, "Doomed note");
    let doomed_id = doomed["id"].as_str().unwrap().to_owned();
    set_tags(&pair.first, &note, &[&a, &b]);
    set_tags(&pair.first, &doomed_id, &[&a]);
    sync(&pair.first);
    sync(&pair.second);
    assert_eq!(tags_of(&pair.second, &note), {
        let mut tags = vec![a.clone(), b.clone()];
        tags.sort();
        tags
    });
    // Each side changes the same note's tags from the same base, and one side
    // deletes a note the other tags.
    set_tags(&pair.first, &note, &[&a, &c]);
    set_tags(&pair.second, &note, &[&a, &b, &d]);
    set_tags(&pair.second, &doomed_id, &[&a, &b]);
    let delete = crate::store::mutations::Delete {
        id: doomed_id.clone(),
        expected: doomed["revision"].as_str().unwrap().to_owned(),
    };
    first
        .write(move |tx| crate::store::mutations::apply(tx, &[], &[delete], Some("2026-10-31")))
        .unwrap();
    sync(&pair.first);
    sync(&pair.second);
    sync(&pair.first);
    // Added on either side and not removed on the other: Alpha stays, Beta was
    // removed by the first, Gamma and Delta were each added by one side.
    let mut expected = vec![a, c, d];
    expected.sort();
    for store in [&pair.first, &pair.second] {
        assert_eq!(tags_of(store, &note), expected);
        assert_eq!(tags_of(store, &doomed_id), Vec::<String>::new());
        assert!(load_missing(store, &doomed_id));
        assert_eq!(decision_items(store), Vec::<Value>::new());
    }
    assert_eq!(
        pair.first.status().unwrap().head,
        pair.second.status().unwrap().head
    );
    // The merged edge file holds exactly the merged edges.
    let repo = crate::versioning::checkpoints::open(&pair.first.root).unwrap();
    let tree = repo.head().unwrap().peel_to_tree().unwrap();
    let path = crate::domain::project::edge_files::path_for(
        crate::domain::project::edge_files::TAG,
        &crate::domain::project::identity::ItemId::try_from(note.as_str()).unwrap(),
    );
    let bytes = repo
        .find_blob(tree.get_path(std::path::Path::new(&path)).unwrap().id())
        .unwrap()
        .content()
        .to_vec();
    let lines: Vec<String> = String::from_utf8(bytes)
        .unwrap()
        .lines()
        .filter(|line| line.starts_with(&note))
        .map(str::to_owned)
        .collect();
    assert_eq!(
        lines,
        expected
            .iter()
            .map(|tag| format!("{note}\t{tag}"))
            .collect::<Vec<_>>()
    );
    drop(tree);
    drop((first, repo));
    pair.close();
}

fn load_missing(store: &History, id: &str) -> bool {
    crate::versioning::test_support::read(&store.root, id)
        .unwrap()
        .is_none()
}
