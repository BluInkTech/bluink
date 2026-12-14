// SPDX-License-Identifier: MPL-2.0
// Copyright (c) 2023–2026 BluInk
#![allow(
    clippy::unwrap_used,
    reason = "Shared test fixtures fail immediately on invalid setup."
)]
use super::validation::Snapshot;
use crate::domain::project::{
    candidate::{Dependency, dependencies},
    item, named_items,
};
use serde_json::{Value, json};
use std::{
    cell::RefCell,
    collections::{BTreeMap, BTreeSet},
};
pub(super) fn id(number: usize) -> String {
    format!("01a0e2a0-0000-7000-8000-{number:012}")
}
pub(super) fn config() -> Value {
    json!({"format":"bluink-project","formatVersion":20,"id":id(9000),"startPage":{"kind":"dashboard","id":id(2)},"analytics":{"timezone":"UTC"}})
}
pub(super) fn record(id: &str, kind: &str, content: Value) -> Value {
    let mut value = json!({"format":"bluink.item","formatVersion":20,"id":id,"revision":"revision-1", "createdAt":"2026-10-30T10:00:00.000Z","modifiedAt":"2026-10-30T10:00:00.000Z","meta":{"type":kind,"state":"active"},"analytics":{}});
    value["content"] = content;
    value
}
/// All notes, the built-in smart folder every candidate has.
pub(super) fn all_notes(number: usize) -> Value {
    let mut folder = record(
        &id(number),
        "smart_folder",
        json!({"query":{"version":1,"clauses":[],"sort":[]},"position":"i","builtin":"all_notes"}),
    );
    folder["meta"]["title"] = json!("All notes");
    folder
}
/// A dashboard inside All notes, with the starter's Today widgets. Its
/// links name the starter's dashboards by key, so they are left out.
pub(super) fn dashboard(number: usize) -> Value {
    let starter: Value = serde_json::from_str(include_str!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/resources/workspace-starter.json"
    )))
    .unwrap();
    let home = &starter["dashboards"][0];
    let widgets: Vec<Value> = home["widgets"]
        .as_array()
        .unwrap()
        .iter()
        .enumerate()
        .map(|(index, widget)| {
            let mut widget = widget.clone();
            widget["id"] = json!(id(number * 100 + index));
            if widget["config"]["kind"] == "links" {
                widget["config"]["links"] = json!([]);
            }
            // A Notes or Tasks section's tabs take identities as its widget does.
            for (tab, each) in widget["config"]
                .get_mut("tabs")
                .and_then(Value::as_array_mut)
                .into_iter()
                .flatten()
                .enumerate()
            {
                each["id"] = json!(id(number * 1000 + 500 + index * 10 + tab));
            }
            widget
        })
        .collect();
    let mut dashboard = record(
        &id(number),
        "dashboard",
        json!({"folderId":id(1),"position":"r","widgets":widgets}),
    );
    dashboard["meta"]["title"] = json!("Today");
    dashboard
}
pub(super) fn page(number: usize) -> Value {
    record(
        &id(number),
        "page",
        json!({"document":{"type":"doc","content":[{"type":"paragraph","attrs":{"id":id(number + 1000)},"content":[{"type":"text","text":"Text"}]}]}}),
    )
}
pub(super) fn publication(number: usize, root: usize) -> Value {
    let mut item = record(
        &id(number),
        "publication",
        json!({
            "kind":"publication", "selectedOutput":"html", "rootPageId":id(root),
            "outline":[], "selectionRules":[], "themeId":"classic",
            "targets":{"pdf":{"profile":"default","outsideLinks":"text-only"},"html":{"outsideLinks":"text-only"},"docx":{"outsideLinks":"text-only"},"epub":{"outsideLinks":"text-only"},"site":{"layout":"documentation","outsideLinks":"text-only"}}
        }),
    );
    item["meta"]["title"] = json!("Publication");
    item
}
/// A tag's ID in these fixtures. Tags have ordinary IDs; a hash of the name
/// keeps the fixtures readable.
pub(super) fn tag_id(name: &str) -> String {
    named_items::id("tag", name)
}
/// A declaration: a tag record named `key`, or a label, property or snippet.
pub(super) fn named(kind: &str, key: &str) -> Value {
    if kind == "tag" {
        let mut tag = record(&tag_id(key), kind, json!({"name":key}));
        tag["meta"]["title"] = json!(key);
        return tag;
    }
    let mut content = json!({"key":key});
    if kind == "property" {
        content["valueType"] = json!("text");
    }
    if kind == "snippet" {
        content["paragraph"] =
            json!({"type":"paragraph","content":[{"type":"text","text":"Reference"}]});
    }
    record(&named_items::id(kind, key), kind, content)
}
pub(super) fn snapshot(values: &[Value]) -> Memory {
    let mut items: BTreeMap<_, _> = values
        .iter()
        .map(|value| (value["id"].as_str().unwrap().to_owned(), value.clone()))
        .collect();
    items.entry(id(1)).or_insert_with(|| all_notes(1));
    let mut incoming: BTreeMap<_, BTreeSet<_>> = BTreeMap::new();
    for (id, value) in &items {
        item::validate_item(value, id).unwrap();
        for dependency in dependencies(value).unwrap() {
            incoming.entry(dependency).or_default().insert(id.clone());
        }
    }
    Memory {
        items,
        incoming,
        reads: RefCell::new(BTreeMap::new()),
        queries: RefCell::new(BTreeMap::new()),
        fail_lookup: false,
        fail_read: None,
    }
}

pub(super) struct Memory {
    pub(super) items: BTreeMap<String, Value>,
    pub(super) incoming: BTreeMap<Dependency, BTreeSet<String>>,
    pub(super) reads: RefCell<BTreeMap<String, usize>>,
    pub(super) queries: RefCell<BTreeMap<Dependency, usize>>,
    pub(super) fail_lookup: bool,
    pub(super) fail_read: Option<String>,
}
impl Snapshot for Memory {
    fn read(&self, id: &str) -> Result<Option<Value>, String> {
        *self.reads.borrow_mut().entry(id.to_owned()).or_default() += 1;
        if self.fail_read.as_deref() == Some(id) {
            return Err("Snapshot read failed".into());
        }
        Ok(self.items.get(id).cloned())
    }
    fn dependents(&self, dependency: &Dependency) -> Result<BTreeSet<String>, String> {
        *self
            .queries
            .borrow_mut()
            .entry(dependency.clone())
            .or_default() += 1;
        if self.fail_lookup {
            return Err("Snapshot dependency index is unavailable".into());
        }
        Ok(self.incoming.get(dependency).cloned().unwrap_or_default())
    }
}
