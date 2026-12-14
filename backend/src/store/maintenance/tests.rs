// SPDX-License-Identifier: MPL-2.0
// Copyright (c) 2023–2026 BluInk

use super::*;
use crate::store::{
    item::{ExpectedRevision, PreparedItem},
    receipts::{self, Submission},
};
use serde_json::{Value, json};
use uuid::Uuid;

fn page(text: &str, previous: Option<&Value>) -> Value {
    let mut input = json!({"meta":{"type":"page","title":"Retention"},
        "content":{"document":{"type":"doc","content":[{"type":"paragraph","attrs":{"id":"a"},"content":[{"type":"text","text":text}]}]}}});
    if let Some(previous) = previous {
        input["id"] = previous["id"].clone();
    }
    crate::store::commands::assemble_item(&input, previous, "UTC").unwrap()
}

fn counts(store: &Store) -> (i64, i64) {
    store
        .read(|tx| {
            Ok(tx.query_row(
                "SELECT (SELECT count(*) FROM revision_hash),(SELECT count(*) FROM submission)",
                [],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )?)
        })
        .unwrap()
}

/// Two revisions of one page, each with digests, and the receipt of the save
/// that made the second.
fn two_revisions(store: &Store) {
    let first = page("First", None);
    let second = page("Second", Some(&first));
    let (base, accepted) = (
        first["revision"].as_str().unwrap().to_owned(),
        second["revision"].as_str().unwrap().to_owned(),
    );
    let id = first["id"].as_str().unwrap().to_owned();
    let original = PreparedItem::new(&first).unwrap();
    store
        .write(move |tx| original.install(tx, ExpectedRevision::New).map(|_| ()))
        .unwrap();
    let edited = PreparedItem::new(&second).unwrap();
    store
        .write(move |tx| {
            let local = edited.install(tx, ExpectedRevision::Exact(&base))?;
            let submission = Submission {
                item: local,
                device: "test",
                id: &id,
                hash: "hash",
                base: &base,
            };
            receipts::complete(tx, &submission, &accepted, &json!({"kind":"ack"}))
        })
        .unwrap();
}

#[test]
fn old_digests_and_receipts_expire_but_the_current_revision_keeps_its_own() {
    let root = tempfile::tempdir().unwrap();
    let store = Store::create(root.path(), Uuid::now_v7()).unwrap();
    two_revisions(&store);
    assert_eq!(counts(&store), (2, 1));
    let now = crate::time::epoch_millis(jiff::Timestamp::now());
    // A day later the receipt goes; the superseded digests stay for a month.
    let pruned = prune(&store, now + DRAFT_WINDOW_MS + 1).unwrap();
    assert_eq!((pruned.receipts, pruned.revision_hashes), (1, 0));
    let pruned = prune(&store, now + BASE_WINDOW_MS + 1).unwrap();
    assert_eq!((pruned.receipts, pruned.revision_hashes), (0, 1));
    assert_eq!(counts(&store), (1, 0));
}

#[test]
fn a_backup_pin_survives_restart_and_holds_back_pruning() {
    let root = tempfile::tempdir().unwrap();
    let store = Store::create(root.path(), Uuid::now_v7()).unwrap();
    two_revisions(&store);
    let pin = protect(&store, "backup", &root.path().join("complete-backup")).unwrap();
    let later = crate::time::epoch_millis(jiff::Timestamp::now()) + BASE_WINDOW_MS + 1;
    let pruned = prune(&store, later).unwrap();
    assert_eq!((pruned.receipts, pruned.revision_hashes), (0, 0));
    drop(store);
    let store = Store::open(root.path()).unwrap();
    assert!(store.read(protected).unwrap());
    release(&store, pin).unwrap();
    let pruned = prune(&store, later).unwrap();
    assert_eq!((pruned.receipts, pruned.revision_hashes), (1, 1));
}

#[test]
fn a_pin_left_by_a_stopped_copy_is_reclaimed_and_a_running_one_is_kept() {
    let root = tempfile::tempdir().unwrap();
    let store = Store::create(root.path(), Uuid::now_v7()).unwrap();
    let running = protect(&store, "backup", &root.path().join("running")).unwrap();
    let Pin { lock, .. } = protect(&store, "export", &root.path().join("crashed")).unwrap();
    // The process that held this lock has gone; its row stays behind.
    drop(lock);
    reclaim(&store).unwrap();
    let pins: Vec<String> = store
        .read(|transaction| {
            let mut statement = transaction.prepare("SELECT id FROM maintenance_pin")?;
            let ids = statement
                .query_map([], |row| row.get(0))?
                .collect::<rusqlite::Result<_>>()?;
            Ok(ids)
        })
        .unwrap();
    assert_eq!(pins, std::slice::from_ref(&running.id));
    release(&store, running).unwrap();
    assert!(!store.read(protected).unwrap());
    assert_eq!(
        std::fs::read_dir(root.path().join(".maintenance"))
            .unwrap()
            .count(),
        0
    );
}
