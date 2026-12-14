// SPDX-License-Identifier: MPL-2.0
// Copyright (c) 2023–2026 BluInk

//! Setup admission and atomic installation.
use super::error::{Result, internal_message, invalid_request};
use crate::domain::project::setup;
use crate::store::{Error, Store};
use serde_json::{Value, json};
use std::collections::BTreeMap;

/// Prepares a setup from a snapshot and commits it, preparing again from a
/// fresh one when a write in between changed what it read: the time zone, a
/// property or tag it reuses, or the place of its folder or dashboard. The
/// request names no versions, so nothing the caller read can be stale, and a
/// conflict is the server's to settle, as `placing` does for a new folder.
pub(crate) fn create_from_setup(store: &Store, input: &Value, title: &str) -> Result<Value> {
    const ATTEMPTS: usize = 8;
    let mut attempts = 1;
    loop {
        match prepare(store, input, title)?.commit(store) {
            Err(Error::RevisionConflict) if attempts < ATTEMPTS => attempts += 1,
            result => return result.map_err(Into::into),
        }
    }
}

pub(super) struct PreparedSetup {
    plan: setup::SetupPlan,
    changes: Vec<crate::store::mutations::PreparedChange>,
    expected: BTreeMap<String, Option<String>>,
    timezone: String,
}

/// Where a setup's records go, and All notes: a new folder goes after the
/// others with its dashboard alone inside it; without a folder, the
/// dashboard goes after All notes' own.
fn places(
    tx: &rusqlite::Transaction<'_>,
    has_folder: bool,
) -> crate::store::Result<(String, String, String)> {
    let all_notes = crate::store::folders::require_all_notes(tx)?;
    let last = |records: Vec<Value>| {
        crate::domain::project::folders::place(
            &crate::domain::project::folders::Placement::Last,
            &records
                .iter()
                .filter_map(|record| {
                    Some((
                        record["id"].as_str()?.to_owned(),
                        record["content"]["position"].as_str()?.to_owned(),
                    ))
                })
                .collect::<Vec<_>>(),
        )
        .map_err(Error::Invalid)
    };
    let folder = last(crate::store::folders::active(tx, "smart_folder")?)?;
    let dashboard = if has_folder {
        last(Vec::new())?
    } else {
        last(
            crate::store::folders::active(tx, "dashboard")?
                .into_iter()
                .filter(|dashboard| dashboard["content"]["folderId"] == all_notes.as_str())
                .collect(),
        )?
    };
    Ok((folder, dashboard, all_notes))
}

pub(super) fn prepare(store: &Store, input: &Value, title: &str) -> Result<PreparedSetup> {
    let setup = setup::parse_setup(input, title).map_err(invalid_request)?;
    let ids = setup.required_records().map_err(invalid_request)?;
    let (config, records, tags, (position, dashboard_position, all_notes)) = store.read(|tx| {
        let records = ids
            .iter()
            .map(|id| Ok((id.clone(), crate::store::item::read(tx, id, true)?)))
            .collect::<crate::store::Result<Vec<_>>>()?
            .into_iter()
            .filter_map(|(id, value)| value.map(|value| (id, value)))
            .collect::<BTreeMap<_, _>>();
        // Setups name tags, so the active tags are read to resolve them.
        let tags = tx
            .prepare("SELECT uuid FROM item INDEXED BY item_by_title WHERE type='tag' AND state='active'")?
            .query_map([], |row| row.get::<_, String>(0))?
            .collect::<rusqlite::Result<Vec<_>>>()?
            .iter()
            .filter_map(|id| crate::store::item::read(tx, id, true).transpose())
            .collect::<crate::store::Result<Vec<_>>>()?;
        let positions = places(tx, setup.has_folder())?;
        Ok((
            crate::store::project::read_config(tx)?,
            records,
            tags,
            positions,
        ))
    })?;
    let timezone = config["analytics"]["timezone"]
        .as_str()
        .ok_or_else(|| internal_message("Project has no timezone"))?;
    let plan = crate::store::commands::with_authoring_values(|values| {
        setup::prepare_from_setup(
            &setup,
            title,
            &setup::SetupPlaces {
                folder: &position,
                dashboard: &dashboard_position,
                all_notes: &all_notes,
            },
            &records,
            &tags,
            timezone,
            values,
        )
    })
    .map_err(invalid_request)?;
    let changes = plan
        .related
        .iter()
        .chain(&plan.folder)
        .chain(std::iter::once(&plan.dashboard))
        .map(|value| {
            let id = value["id"]
                .as_str()
                .ok_or_else(|| Error::Invalid("Setup item has no ID".into()))?;
            let expected = records
                .get(id)
                .and_then(|record| record["revision"].as_str())
                .map(str::to_owned);
            crate::store::mutations::PreparedChange::new(value.clone(), expected)
        })
        .collect::<crate::store::Result<Vec<_>>>()?;

    // A reused tag must still be active when the setup commits.
    let reused_tags = plan
        .tags
        .values()
        .flatten()
        .filter(|id| !plan.related.iter().any(|item| item["id"] == id.as_str()))
        .filter_map(|id| {
            tags.iter()
                .find(|tag| tag["id"] == id.as_str())
                .map(|tag| (id.clone(), tag["revision"].as_str().map(str::to_owned)))
        })
        .collect::<Vec<_>>();
    let expected = ids
        .into_iter()
        .map(|id| {
            let revision = records
                .get(&id)
                .and_then(|value| value["revision"].as_str())
                .map(str::to_owned);
            (id, revision)
        })
        .chain(reused_tags)
        .collect();
    Ok(PreparedSetup {
        plan,
        changes,
        expected,
        timezone: timezone.to_owned(),
    })
}

impl PreparedSetup {
    pub(super) fn commit(self, store: &Store) -> crate::store::Result<Value> {
        let Self {
            plan,
            changes,
            expected,
            timezone,
        } = self;
        let mut related = plan.related.clone();
        let tags = plan.tags.clone();
        let dashboard = plan.dashboard.clone();
        let folder = plan.folder.clone();
        store
            .write(move |tx| {
                if crate::store::project::read_config(tx)?["analytics"]["timezone"].as_str()
                    != Some(timezone.as_str())
                {
                    return Err(Error::RevisionConflict);
                }
                // Reused declarations and snippets must still be the captured facts.
                for (id, expected) in expected {
                    let current = crate::store::item::read_header(tx, &id)?;
                    if current
                        .as_ref()
                        .and_then(|header| header.value["revision"].as_str())
                        != expected.as_deref()
                    {
                        return Err(Error::RevisionConflict);
                    }
                }
                let generation = crate::store::mutations::apply(tx, &changes, &[], None)?;
                // The dashboard's folder, and the folders and links its
                // widgets name, are active, as any local write of a
                // dashboard needs.
                crate::store::commands::validate_state(tx, None, &dashboard)?;
                // A new folder opens on that dashboard, inside it.
                if let Some(folder) = &folder {
                    crate::store::commands::validate_state(tx, None, folder)?;
                }
                // New tags keep active tag names unique, as any local write does.
                for item in &related {
                    crate::store::commands::validate_tag_name(tx, None, item)?;
                }
                // Templates and pages get their tags as edges in the same write.
                for item in &mut related {
                    if let Some(tags) = item["id"].as_str().and_then(|id| tags.get(id)) {
                        crate::store::commands::write_new_tags(tx, item, tags, generation)?;
                        item["tags"] = json!(tags);
                    }
                }
                Ok(related)
            })
            .map(|related| {
                json!({"folder":plan.folder,"dashboard":plan.dashboard,"relatedItems":related})
            })
    }
}
