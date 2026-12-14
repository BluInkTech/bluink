// SPDX-License-Identifier: MPL-2.0
// Copyright (c) 2023–2026 BluInk
use super::*;
use crate::domain::project::identity::ItemId;
use serde_json::{Value, json};
use std::path::PathBuf;

#[cfg(test)]
mod stock_client;

struct Fixture {
    store: std::sync::Arc<History>,
    root: PathBuf,
    temporary: tempfile::TempDir,
}
impl Fixture {
    fn new() -> Self {
        let temporary = tempfile::tempdir().unwrap();
        let root = temporary.path().join("project");
        crate::versioning::test_support::create(&root, "UTC").unwrap();
        let store = History::register(&root, temporary.path().join("user").to_str()).unwrap();
        store.initialize().unwrap();
        Self {
            store,
            root,
            temporary,
        }
    }
    fn page(&self, text: &str) -> Value {
        crate::versioning::test_support::save(&self.root, json!({"meta":{"type":"page","title":text},"content":{"document":{"type":"doc","content":[{"type":"paragraph","content":[{"type":"text","text":text}]}]}}}), None, "2026-10-30").unwrap()["item"].clone()
    }
    fn close(self) {
        self.store.stop().unwrap();
        drop(self.store);
        self.temporary.close().unwrap();
    }
}

#[test]
fn named_versions_are_idempotent_and_read_original_content_without_a_remote() {
    let fixture = Fixture::new();
    let page = fixture.page("Original text");
    let request = model::NamedVersionRequest {
        request_id: uuid::Uuid::now_v7().to_string(),
        title: "First draft".into(),
        item_id: page["id"].as_str().map(str::to_owned),
    };
    let version = fixture.store.named_version(&request).unwrap();
    crate::versioning::test_support::save(
        &fixture.root,
        json!({"id":page["id"],"meta":{"title":"Changed title"}}),
        page["revision"].as_str(),
        "2026-10-30",
    )
    .unwrap();
    assert_eq!(fixture.store.named_version(&request).unwrap(), version);
    let original = fixture
        .store
        .historical_item(&model::HistoryItemRequest {
            commit_id: version.commit_id.clone(),
            item_id: page["id"].as_str().unwrap().into(),
        })
        .unwrap();
    assert_eq!(original, Some(page));
    // An item the checkpoint doesn't hold is absent, not an error.
    let absent = fixture
        .store
        .historical_item(&model::HistoryItemRequest {
            commit_id: version.commit_id.clone(),
            item_id: "01a264fc-0000-7000-8000-000000000000".into(),
        })
        .unwrap();
    assert_eq!(absent, None);
    assert!(fixture.store.status().unwrap().dirty);
    let repo = crate::versioning::checkpoints::open(&fixture.root).unwrap();
    assert!(repo.remotes().unwrap().is_empty());
    assert!(repo.is_bare());
    assert!(!repo.path().join("index").exists());
    assert!(
        !fixture
            .temporary
            .path()
            .join("user/credentials.json")
            .exists()
    );
    let files = repository::files(&repo, git2::Oid::from_str(&version.commit_id).unwrap()).unwrap();
    assert!(files.keys().all(|path| {
        ![".cache", ".revisions", "analytics", ".transactions"]
            .iter()
            .any(|prefix| path.starts_with(prefix))
    }));
    drop(repo);
    fixture.close();
}

#[test]
fn local_assets_use_git_blobs_and_historical_bytes_survive_replacement() {
    let fixture = Fixture::new();
    let page = fixture.page("Images");
    let id = page["id"].as_str().unwrap();
    crate::versioning::test_support::asset(&fixture.root, id, "cover.png", b"original-image")
        .unwrap();
    let first = fixture.store.checkpoint().unwrap().head.unwrap();
    crate::versioning::test_support::asset(&fixture.root, id, "cover.png", b"new-image").unwrap();
    let replacement = fixture.store.checkpoint().unwrap().head.unwrap();
    let historical = fixture
        .store
        .historical_asset(&first, id, "cover.png")
        .unwrap();
    assert_eq!(std::fs::read(historical).unwrap(), b"original-image");
    let history = fixture
        .store
        .history(&model::HistoryRequest {
            item_id: Some(id.into()),
            before: None,
            limit: None,
        })
        .unwrap();
    assert_eq!(
        history.entries[0].id, replacement,
        "An asset-only edit belongs in its owner's history"
    );
    let repo = crate::versioning::checkpoints::open(&fixture.root).unwrap();
    let tree = repo
        .find_commit(git2::Oid::from_str(&first).unwrap())
        .unwrap()
        .tree()
        .unwrap();
    let entry = tree
        .get_path(
            &ItemId::try_from(id)
                .unwrap()
                .asset_directory(std::path::Path::new(""))
                .join("cover.png"),
        )
        .unwrap();
    assert_eq!(
        repo.find_blob(entry.id()).unwrap().content(),
        b"original-image"
    );
    drop(entry);
    drop(tree);
    drop(repo);
    fixture.close();
}

#[test]
fn no_change_page_versions_remain_visible_and_conflicting_retries_are_rejected() {
    let fixture = Fixture::new();
    let page = fixture.page("Named version");
    let head = fixture.store.checkpoint().unwrap().head.unwrap();
    let request = model::NamedVersionRequest {
        request_id: uuid::Uuid::now_v7().to_string(),
        title: "Review copy".into(),
        item_id: page["id"].as_str().map(str::to_owned),
    };
    let version = fixture.store.named_version(&request).unwrap();
    assert_eq!(version.commit_id, head);
    let history = fixture
        .store
        .history(&model::HistoryRequest {
            item_id: request.item_id.clone(),
            before: None,
            limit: None,
        })
        .unwrap();
    assert!(
        history
            .entries
            .iter()
            .any(|entry| entry.named_versions.contains(&version))
    );
    let request = model::NamedVersionRequest {
        title: "Different request".into(),
        ..request
    };
    assert!(fixture.store.named_version(&request).is_err());
    fixture.close();
}

#[test]
fn bulk_checkpoints_persist_every_record_and_reopening_creates_no_empty_commit() {
    let fixture = Fixture::new();
    let pages: Vec<_> = (0..520)
        .map(|index| fixture.page(&format!("Bulk page {index}")))
        .collect();
    let head = fixture.store.checkpoint().unwrap().head.unwrap();
    let repo = crate::versioning::checkpoints::open(&fixture.root).unwrap();
    let tree = repo
        .find_commit(git2::Oid::from_str(&head).unwrap())
        .unwrap()
        .tree()
        .unwrap();
    for page in &pages {
        let path = ItemId::try_from(page["id"].as_str().unwrap())
            .unwrap()
            .path(std::path::Path::new(""));
        let entry = tree.get_path(&path).unwrap();
        let saved: Value =
            serde_json::from_slice(repo.find_blob(entry.id()).unwrap().content()).unwrap();
        assert_eq!(&saved, page);
    }
    assert!(
        std::fs::read_dir(repo.path().join("objects/pack"))
            .unwrap()
            .any(|entry| entry
                .unwrap()
                .path()
                .extension()
                .is_some_and(|extension| extension == "pack"))
    );
    drop(tree);
    drop(repo);
    fixture.store.initialize().unwrap();
    assert_eq!(
        fixture.store.status().unwrap().head.as_deref(),
        Some(head.as_str())
    );
    assert!(!fixture.store.status().unwrap().dirty);
    fixture.close();
}
