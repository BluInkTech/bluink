// SPDX-License-Identifier: MPL-2.0
// Copyright (c) 2023–2026 BluInk

//! Renaming a label, or taking it off, across every paragraph that carries it.
use rusqlite::Transaction;
use serde::Serialize;
use serde_json::{Map, json};

use super::{Error, Result, Store, commands, item, mutations, project};
use crate::domain::project::{facets, named_items};

/// How many notes a relabelling changed.
#[derive(Debug, Serialize, PartialEq)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub(crate) struct Relabelled {
    pub(crate) items: usize,
}

/// Every item whose paragraphs carry the label `key`, archived ones included.
fn labelled_items(tx: &Transaction<'_>, key: &str) -> Result<Vec<String>> {
    let mut statement = tx.prepare_cached(
        "SELECT source.uuid FROM entity label
         JOIN relation r ON r.target_id=label.id AND r.kind='label'
         JOIN entity source ON source.id=r.source_id
         WHERE label.named_kind='label' AND label.named_key=?1",
    )?;
    let rows = statement.query_map([key], |row| row.get(0))?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

/// Gives every paragraph labelled `from` the label `into` in its place, or no
/// label when `into` is absent, and archives `from`'s declaration, in one
/// write. `into` is declared if it is new; if it exists, the two merge. Each
/// note's new version is prepared outside the writer, which rechecks its
/// revision.
pub(crate) fn relabel(store: &Store, from: &str, into: Option<&str>) -> Result<Relabelled> {
    facets::validate_label_key(from).map_err(Error::Invalid)?;
    if let Some(into) = into {
        facets::validate_label_key(into).map_err(Error::Invalid)?;
        if into == from {
            return Err(Error::Invalid("Choose a different name.".to_owned()));
        }
    }
    let from_id = named_items::id("label", from);
    let into_id = into.map(|key| named_items::id("label", key));
    let (items, declared, target, config) = store.read(|tx| {
        let items = labelled_items(tx, from)?
            .iter()
            .map(|id| item::read(tx, id, true)?.ok_or(Error::NotFound))
            .collect::<Result<Vec<_>>>()?;
        let declared = item::read_header(tx, &from_id)?
            .is_some_and(|header| header.value["meta"]["state"] == "active");
        let target = into_id
            .as_deref()
            .map(|id| item::read(tx, id, true))
            .transpose()?
            .flatten();
        Ok((items, declared, target, project::read_config(tx)?))
    })?;
    if items.is_empty() && !declared {
        return Err(Error::Invalid(format!("There is no label {from}.")));
    }
    let timezone = config["analytics"]["timezone"]
        .as_str()
        .ok_or_else(|| Error::Invalid("Project has no timezone.".to_owned()))?;
    let mut changes = Vec::new();
    for previous in &items {
        let mut content = previous["content"].clone();
        if !facets::relabel(&mut content["document"], from, into) {
            continue;
        }
        let next = commands::assemble_item(
            &json!({"id": previous["id"], "meta": {}, "content": content}),
            Some(previous),
            timezone,
        )
        .map_err(Error::Invalid)?;
        changes.push(mutations::PreparedChange::new(
            next,
            previous["revision"].as_str().map(str::to_owned),
        )?);
    }
    let relabelled = changes.len();
    if let (Some(into), Some(into_id)) = (into, into_id)
        && !target
            .as_ref()
            .is_some_and(|label| label["meta"]["state"] == "active")
    {
        let next = commands::assemble_item(
            &json!({"id": into_id, "meta": {"type": "label", "state": "active", "title": into}, "content": {"key": into}}),
            target.as_ref(),
            timezone,
        )
        .map_err(Error::Invalid)?;
        changes.push(mutations::PreparedChange::new(
            next,
            target
                .as_ref()
                .and_then(|label| label["revision"].as_str())
                .map(str::to_owned),
        )?);
    }
    store.write(move |tx| {
        mutations::apply(tx, &changes, &[], None)?;
        if let Some(header) = item::read_header(tx, &from_id)?
            .filter(|header| header.value["meta"]["state"] == "active")
        {
            let revision = header.value["revision"]
                .as_str()
                .ok_or_else(|| Error::corrupt("Label has no revision."))?
                .to_owned();
            let patch = Map::from_iter([("state".into(), json!("archived"))]);
            mutations::metadata_from(tx, &from_id, &header, &revision, &patch)?;
        }
        Ok(Relabelled { items: relabelled })
    })
}

#[cfg(test)]
mod tests {
    use super::relabel;
    use crate::store::{Store, item, mutations};
    use serde_json::{Value, json};
    use uuid::Uuid;

    fn page(store: &Store, labels: &[&str]) -> Value {
        let page = crate::store::commands::assemble_item(
            &json!({"meta":{"type":"page","title":"A page"},"content":{"document":{"type":"doc","content":[
                {"type":"paragraph","attrs":{"labels":labels},"content":[{"type":"text","text":"Words"}]}
            ]}}}),
            None,
            "UTC",
        )
        .unwrap();
        let change = mutations::PreparedChange::new(page.clone(), None).unwrap();
        store
            .write(move |tx| mutations::apply(tx, &[change], &[], None))
            .unwrap();
        page
    }

    fn labels(store: &Store, page: &Value) -> Value {
        let id = page["id"].as_str().unwrap().to_owned();
        let read = store.read(|tx| item::read(tx, &id, true)).unwrap().unwrap();
        read["content"]["document"]["content"][0]["attrs"]["labels"].clone()
    }

    #[test]
    fn a_label_is_renamed_merged_and_removed_across_notes() {
        let root = tempfile::tempdir().unwrap();
        let store = Store::create(root.path(), Uuid::now_v7()).unwrap();
        store
            .write(|tx| {
                let project: String =
                    tx.query_row("SELECT project_uuid FROM project_state", [], |row| row.get(0))?;
                crate::store::git::put_record(
                    tx,
                    "bluink.json",
                    &json!({"format":"bluink-project","formatVersion":20,"id":project,"startPage":{"kind":"dashboard","id":Uuid::now_v7().to_string()},"analytics":{"timezone":"UTC"}}),
                    &Uuid::now_v7().to_string(),
                    1,
                )
            })
            .unwrap();
        crate::application::catalogue_writes::create_label(&store, "quote").unwrap();
        let first = page(&store, &["quote"]);
        let second = page(&store, &["quote", "evidence"]);
        assert_eq!(relabel(&store, "quote", Some("evidence")).unwrap().items, 2);
        assert_eq!(labels(&store, &first), json!(["evidence"]));
        assert_eq!(labels(&store, &second), json!(["evidence"]));
        let catalogue = store.read(crate::store::query::label_catalogue).unwrap();
        let keys: Vec<_> = catalogue.iter().map(|label| label.key.as_str()).collect();
        assert_eq!(keys, ["evidence"]);
        assert_eq!(relabel(&store, "evidence", None).unwrap().items, 2);
        assert_eq!(labels(&store, &first), json!([]));
        assert!(relabel(&store, "evidence", None).is_err());
    }
}
