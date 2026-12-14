// SPDX-License-Identifier: MPL-2.0
// Copyright (c) 2023–2026 BluInk

use super::*;
use crate::store::{
    commands::assemble_item,
    mutations::{self, Delete, PreparedChange},
};
use crate::versioning::{checkpoints, test_support};
use uuid::Uuid;

const DEVICE: &str = "00000000-0000-7000-8000-000000000001";

/// A project with two active tags and one untagged page, all checkpointed.
struct Fixture {
    root: tempfile::TempDir,
    store: Store,
    page: Value,
    tags: [String; 2],
}

fn fixture() -> Fixture {
    let root = tempfile::tempdir().unwrap();
    let store = Store::create(root.path(), Uuid::now_v7()).unwrap();
    let tag = |name: &str| {
        assemble_item(
            &json!({"meta":{"type":"tag"},"content":{"name":name}}),
            None,
            "UTC",
        )
        .unwrap()
    };
    let (first, second) = (tag("History"), tag("Science"));
    let mut tags = [
        first["id"].as_str().unwrap().to_owned(),
        second["id"].as_str().unwrap().to_owned(),
    ];
    tags.sort();
    let page = assemble_item(
        &json!({"meta":{"type":"page","title":"A note"},"content":{"document":{"type":"doc","content":[{"type":"paragraph","attrs":{"id":"first"}}]}}}),
        None,
        "UTC",
    )
    .unwrap();
    let changes = [first, second, page.clone()]
        .into_iter()
        .map(|value| PreparedChange::new(value, None).unwrap())
        .collect::<Vec<_>>();
    store
        .write(move |tx| {
            mutations::apply(tx, &changes, &[], Some("2026-11-25"))?;
            let project: String =
                tx.query_row("SELECT project_uuid FROM project_state", [], |row| row.get(0))?;
            git::put_record(
                tx,
                "bluink.json",
                &json!({"format":"bluink-project","formatVersion":20,"id":project,"startPage":{"kind":"dashboard","id":Uuid::now_v7().to_string()},"analytics":{"timezone":"UTC"}}),
                &Uuid::now_v7().to_string(),
                1,
            )
        })
        .unwrap();
    checkpoints::initialize(root.path()).unwrap();
    test_support::checkpoint(root.path(), &store, DEVICE).unwrap();
    Fixture {
        root,
        store,
        page,
        tags,
    }
}

impl Fixture {
    fn id(&self) -> &str {
        self.page["id"].as_str().unwrap()
    }

    fn path(&self) -> String {
        edge_files::path_for(TAG, &ItemId::try_from(self.id()).unwrap())
    }

    fn dirty(&self) -> Vec<(String, String)> {
        self.store
            .read(|tx| {
                Ok(tx
                    .prepare("SELECT path,source_kind FROM dirty_path ORDER BY path")?
                    .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?
                    .collect::<rusqlite::Result<_>>()?)
            })
            .unwrap()
    }

    /// The edge file at the head checkpoint, if it has one.
    fn checkpointed(&self) -> Option<String> {
        test_support::checkpoint(self.root.path(), &self.store, DEVICE).unwrap();
        let repo = checkpoints::open(self.root.path()).unwrap();
        let tree = repo.head().unwrap().peel_to_tree().unwrap();
        tree.get_path(std::path::Path::new(&self.path()))
            .ok()
            .map(|entry| {
                String::from_utf8(repo.find_blob(entry.id()).unwrap().content().to_vec()).unwrap()
            })
    }
}

#[test]
fn setting_tags_writes_edges_without_a_new_revision_and_marks_their_file() {
    let fixture = fixture();
    let id = fixture.id().to_owned();
    let generation = || fixture.store.read_changes(None).unwrap().cursor.generation;
    let before = generation();
    // Unsorted and repeated tags are stored as a set.
    let tags = set_item_tags(
        &fixture.store,
        &id,
        vec![
            fixture.tags[1].clone(),
            fixture.tags[0].clone(),
            fixture.tags[1].clone(),
        ],
    )
    .unwrap();
    assert_eq!(tags, fixture.tags);
    assert_ne!(generation(), before);
    assert_eq!(fixture.dirty(), [(fixture.path(), "relation".to_owned())]);
    let (revision, read) = fixture
        .store
        .read(|tx| {
            Ok((
                item::read(tx, &id, true)?.unwrap(),
                read_with_tags(tx, &id, false)?.unwrap(),
            ))
        })
        .unwrap();
    // The item, its revision and its bytes are unchanged; readers see the tags.
    assert_eq!(revision, fixture.page);
    assert!(revision.get("tags").is_none());
    assert_eq!(read["tags"], json!(fixture.tags));
    // The same set again is a true no-op.
    let unchanged = generation();
    set_item_tags(&fixture.store, &id, fixture.tags.to_vec()).unwrap();
    assert_eq!(generation(), unchanged);
    // A local write may only add active tags, and only to notes and templates.
    let unknown = Uuid::now_v7().to_string();
    assert!(set_item_tags(&fixture.store, &id, vec![unknown]).is_err());
    assert!(
        set_item_tags(
            &fixture.store,
            &fixture.tags[0],
            vec![fixture.tags[1].clone()]
        )
        .is_err()
    );
    assert!(set_item_tags(&fixture.store, &id, vec![fixture.tags[0].to_uppercase()]).is_err());
    assert_eq!(
        fixture.store.read(|tx| tags_of(tx, &id)).unwrap(),
        fixture.tags
    );
}

#[test]
fn checkpoints_write_sorted_edge_files_and_remove_emptied_ones() {
    let fixture = fixture();
    let id = fixture.id().to_owned();
    assert_eq!(fixture.checkpointed(), None);
    set_item_tags(&fixture.store, &id, fixture.tags.to_vec()).unwrap();
    assert_eq!(
        fixture.checkpointed().unwrap(),
        format!("{id}\t{}\n{id}\t{}\n", fixture.tags[0], fixture.tags[1])
    );
    assert_eq!(fixture.dirty(), Vec::<(String, String)>::new());
    set_item_tags(&fixture.store, &id, Vec::new()).unwrap();
    assert_eq!(fixture.checkpointed(), None);
}

#[test]
fn deleting_a_note_removes_its_edges_and_archiving_keeps_them() {
    let fixture = fixture();
    let id = fixture.id().to_owned();
    set_item_tags(&fixture.store, &id, vec![fixture.tags[0].clone()]).unwrap();
    assert!(fixture.checkpointed().is_some());
    // Archiving the note keeps its tags, and they still guard the tag record.
    let archived = assemble_item(
        &json!({"id":id,"meta":{"state":"archived"}}),
        Some(&fixture.page),
        "UTC",
    )
    .unwrap();
    let revision = archived["revision"].as_str().unwrap().to_owned();
    let change = PreparedChange::new(
        archived,
        Some(fixture.page["revision"].as_str().unwrap().to_owned()),
    )
    .unwrap();
    fixture
        .store
        .write(move |tx| mutations::apply(tx, &[change], &[], Some("2026-11-25")))
        .unwrap();
    assert_eq!(
        fixture.store.read(|tx| tags_of(tx, &id)).unwrap(),
        [fixture.tags[0].clone()]
    );
    assert!(fixture.checkpointed().is_some());
    let delete = Delete {
        id: id.clone(),
        expected: revision,
    };
    fixture
        .store
        .write(move |tx| mutations::apply(tx, &[], &[delete], Some("2026-11-25")))
        .unwrap();
    assert_eq!(
        fixture.store.read(|tx| tags_of(tx, &id)).unwrap(),
        Vec::<String>::new()
    );
    assert!(
        fixture
            .dirty()
            .contains(&(fixture.path(), "relation".to_owned()))
    );
    assert_eq!(fixture.checkpointed(), None);
}

#[test]
fn an_incoming_edge_file_replaces_its_bucket_and_keeps_missing_endpoints() {
    let fixture = fixture();
    let id = fixture.id().to_owned();
    set_item_tags(&fixture.store, &id, vec![fixture.tags[0].clone()]).unwrap();
    let missing = Uuid::now_v7().to_string();
    let path = fixture.path();
    let incoming = BTreeSet::from([(id.clone(), missing.clone())]);
    fixture
        .store
        .write(move |tx| install(tx, &path, Some(&incoming)))
        .unwrap();
    assert_eq!(
        fixture.store.read(|tx| tags_of(tx, &id)).unwrap(),
        [missing]
    );
    let path = fixture.path();
    fixture
        .store
        .write(move |tx| install(tx, &path, None))
        .unwrap();
    assert_eq!(
        fixture.store.read(|tx| tags_of(tx, &id)).unwrap(),
        Vec::<String>::new()
    );
}
