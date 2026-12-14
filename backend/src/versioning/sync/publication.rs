// SPDX-License-Identifier: MPL-2.0
//! Preserve the exact refs a push attempted until the destination confirms them.

use crate::{
    store::Store,
    versioning::{Result, failure, transport::Fetched},
};
use git2::{Oid, Repository};
use rusqlite::params;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Deserialize, Serialize)]
struct Targets {
    branch: String,
    tags: BTreeMap<String, String>,
}

pub(super) fn record(
    store: &Store,
    destination: &str,
    head: Oid,
    tags: &BTreeMap<String, Oid>,
) -> Result<()> {
    let targets = serde_json::to_string(&Targets {
        branch: head.to_string(),
        tags: tags
            .iter()
            .map(|(name, oid)| (name.clone(), oid.to_string()))
            .collect(),
    })?;
    let destination = destination.to_owned();
    store.write(move |tx| {
        tx.execute(
            "INSERT INTO push_run(run_id,destination,targets_json,groups_json,phase,started_ms)
             SELECT ?1,?2,?3,'[]','publishing',?4 WHERE NOT EXISTS (
                 SELECT 1 FROM push_run WHERE destination=?2 AND targets_json=?3 AND phase='publishing'
             )",
            params![uuid::Uuid::now_v7().to_string(), destination, targets, crate::time::epoch_millis(jiff::Timestamp::now())],
        )?;
        Ok(())
    }).map_err(|error| failure(error.to_string()))
}

pub(super) fn confirm(
    repo: &Repository,
    store: &Store,
    destination: &str,
    incoming: &Fetched,
) -> Result<()> {
    let Some(tip) = incoming.head else {
        return Ok(());
    };
    let runs = store.read(|tx| {
        Ok(tx.prepare("SELECT run_id,targets_json FROM push_run WHERE destination=?1 AND phase='publishing'")?
            .query_map([destination], |row| Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?)))?
            .collect::<rusqlite::Result<Vec<_>>>()?)
    }).map_err(|error| failure(error.to_string()))?;
    let mut confirmed = Vec::new();
    for (id, encoded) in runs {
        let targets: Targets = serde_json::from_str(&encoded)?;
        let checkpoint = Oid::from_str(&targets.branch)?;
        if (tip == checkpoint || repo.graph_descendant_of(tip, checkpoint)?)
            && targets.tags.iter().all(|(name, oid)| {
                incoming
                    .tags
                    .get(name)
                    .is_some_and(|actual| actual.to_string() == *oid)
            })
        {
            confirmed.push(id);
        }
    }
    if !confirmed.is_empty() {
        store
            .write(move |tx| {
                let mut delete = tx.prepare("DELETE FROM push_run WHERE run_id=?1")?;
                for id in confirmed {
                    delete.execute([id])?;
                }
                Ok(())
            })
            .map_err(|error| failure(error.to_string()))?;
    }
    Ok(())
}
