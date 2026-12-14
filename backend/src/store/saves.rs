// SPDX-License-Identifier: MPL-2.0
// Copyright (c) 2023–2026 BluInk

//! Save benchmarks on the whole-record path: the patched page is assembled
//! and written as one change, as an accepted editor draft is.
use super::{Store, item, mutations, query};
use crate::records::drafts::MergeDraftRequest;
use serde_json::{Value, json};
use std::collections::BTreeMap;
use uuid::Uuid;

mod performance;

fn start(nodes: Vec<Value>) -> (tempfile::TempDir, Store, Value) {
    let root = tempfile::tempdir().unwrap();
    let store = Store::create(root.path(), Uuid::now_v7()).unwrap();
    let page=crate::store::commands::assemble_item(&json!({"meta":{"type":"page","title":"A page"},"content":{"document":{"type":"doc","content":Value::Array(nodes)}}}),None,"UTC").unwrap();
    let change = mutations::PreparedChange::new(page.clone(), None).unwrap();
    store
        .write(move |tx| mutations::apply(tx, &[change], &[], None))
        .unwrap();
    (root, store, page)
}

fn patch(page: &Value, order: &[String], changed: &BTreeMap<String, Value>) -> MergeDraftRequest {
    serde_json::from_value(json!({"id":page["id"],"baseRevision":page["revision"],"device":"test","submissionId":Uuid::now_v7().to_string(),"draft":{"kind":"documentPatch","meta":page["meta"],"content":{},"document":{"order":order,"blocks":changed}}})).unwrap()
}

/// Expand the patch against the current page and write the whole result.
fn apply(store: &Store, request: &MergeDraftRequest) -> Value {
    let current = store
        .read(|tx| item::read(tx, &request.id, true))
        .unwrap()
        .unwrap();
    let mut input = request.draft.expand(&current).unwrap();
    input["id"] = json!(request.id);
    let next = crate::store::commands::assemble_item(&input, Some(&current), "UTC").unwrap();
    let revision = next["revision"].clone();
    let change =
        mutations::PreparedChange::new(next, current["revision"].as_str().map(str::to_owned))
            .unwrap();
    store
        .write(move |tx| mutations::apply(tx, &[change], &[], Some("2026-11-01")))
        .unwrap();
    json!({ "version": revision })
}
