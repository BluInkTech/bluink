// SPDX-License-Identifier: MPL-2.0
// Copyright (c) 2023–2026 BluInk

//! Prepare and validate a complete project before publishing its local directory.
use std::{collections::HashMap, path::Path, sync::Arc, thread};

use rayon::{ThreadPool, ThreadPoolBuilder, prelude::*};
use rusqlite::OptionalExtension;
use serde_json::Value;
use uuid::Uuid;

use crate::domain::project::{config, edge_files, identity::ItemId};
use crate::versioning::checkpoints;

use super::Source;
use crate::store::{
    Error, Result, Store, edges, fields, fts, git, item, project, projections, relations,
};

const BATCH_ITEMS: usize = 128;
const BATCH_BYTES: usize = 8 * 1024 * 1024;
const PREPARATION_WORKERS: usize = 4;

pub(crate) fn import(
    source: &impl Source,
    destination: &Path,
    mut progress: impl FnMut(&str, usize, usize),
) -> Result<()> {
    let destination = crate::store::location::validate(destination)?;
    if destination.try_exists()? {
        return Err(Error::Invalid(
            "Import requires a new project directory.".to_owned(),
        ));
    }
    let parent = destination
        .parent()
        .ok_or_else(|| Error::Invalid("Project requires a parent directory.".to_owned()))?;
    std::fs::create_dir_all(parent)?;
    let stage = tempfile::Builder::new()
        .prefix(".bluink-import-")
        .tempdir_in(parent)?;
    let config =
        config::parse_project_config(&source.read_json("bluink.json")?).map_err(Error::Invalid)?;
    let timezone = config["analytics"]["timezone"]
        .as_str()
        .ok_or_else(|| Error::Invalid("Project has no timezone.".to_owned()))?;
    crate::time::project_timezone(timezone).map_err(Error::Invalid)?;
    let project_id = Uuid::parse_str(
        config["id"]
            .as_str()
            .ok_or_else(|| Error::Invalid("Project has no ID.".to_owned()))?,
    )
    .map_err(|error| Error::Invalid(error.to_string()))?;
    let paths = source.paths()?;
    let head = source.seed_history(stage.path())?;
    let store = Store::create(stage.path(), project_id)?;
    store.tune_for_bulk_load()?;
    let workers = ThreadPoolBuilder::new()
        .num_threads(
            thread::available_parallelism().map_or(1, |count| count.get().min(PREPARATION_WORKERS)),
        )
        .thread_name(|index| format!("bluink-import-{index}"))
        .build()
        .map_err(|error| Error::Internal(error.into()))?;
    let batches = install_items(source, &store, &workers, &paths, &mut progress)?;
    let item_count = batches.iter().map(Vec::len).sum();
    declare_fields(&store)?;
    install_mappings(source, &store, stage.path(), &paths, &mut progress)?;
    for theme_id in store.read(crate::store::theme_packages::ids)? {
        let (_, files) = crate::store::theme_packages::load(stage.path(), &theme_id)?;
        crate::domain::publication::theme::validate_package(&theme_id, &files)
            .map_err(Error::Invalid)?;
    }
    project_items(
        &store,
        &workers,
        &batches,
        item_count,
        head.is_none(),
        &mut progress,
    )?;
    drop(workers);
    progress("Finishing the project", 0, 1);
    finish(&store, &config, head.as_deref())?;
    progress("Checking relationships and statistics", 0, 1);
    {
        // Potentially long checks run on the unpublished database, outside the interactive writer queue.
        let connection = rusqlite::Connection::open(store.path())?;
        if connection.prepare("PRAGMA foreign_key_check")?.exists([])? {
            return Err(Error::Invalid(
                "Imported relationships failed integrity checks.".to_owned(),
            ));
        }
        connection.execute_batch("ANALYZE; PRAGMA optimize;")?;
    }
    progress("Writing the database", 0, 1);
    project::checkpoint(&store)?;
    drop(store);
    // The destination has never been visible to the application. A single rename
    // publishes canonical data, verified objects and history together.
    std::fs::rename(stage.path(), &destination)?;
    progress("Ready", item_count, item_count);
    Ok(())
}

fn install_items(
    source: &impl Source,
    store: &Store,
    workers: &ThreadPool,
    paths: &[String],
    progress: &mut impl FnMut(&str, usize, usize),
) -> Result<Vec<Vec<i64>>> {
    let paths: Vec<_> = paths
        .iter()
        .filter(|path| path.starts_with("items/"))
        .collect();
    let mut batches = Vec::new();
    let mut pending = Vec::new();
    let mut bytes = 0;
    for (offset, path) in paths.iter().enumerate() {
        let raw = source.read_json(path)?;
        bytes += raw.len();
        pending.push((path.as_str(), raw));
        if pending.len() >= BATCH_ITEMS || bytes >= BATCH_BYTES {
            batches.push(flush_items(store, workers, std::mem::take(&mut pending))?);
            bytes = 0;
            progress("Importing canonical items", offset + 1, paths.len());
        }
    }
    if !pending.is_empty() {
        batches.push(flush_items(store, workers, pending)?);
        progress("Importing canonical items", paths.len(), paths.len());
    }
    Ok(batches)
}

fn prepare_item(path: &str, raw: &[u8]) -> Result<item::PreparedItem> {
    let value: Value = serde_json::from_slice(raw)?;
    let id = value["id"]
        .as_str()
        .ok_or_else(|| Error::Invalid("Portable item has no ID.".to_owned()))?;
    let identity = ItemId::try_from(id).map_err(Error::Invalid)?;
    let expected = identity
        .path(Path::new(""))
        .to_string_lossy()
        .replace('\\', "/");
    if expected != path {
        return Err(Error::Invalid(format!(
            "Item ID does not match its portable path: {path}"
        )));
    }
    item::PreparedItem::from_owned(value)
}

fn flush_items(
    store: &Store,
    workers: &ThreadPool,
    items: Vec<(&str, Vec<u8>)>,
) -> Result<Vec<i64>> {
    let items: Vec<_> = workers.install(|| {
        items
            .into_par_iter()
            .map(|(path, raw)| prepare_item(path, &raw))
            .collect()
    });
    let items = items.into_iter().collect::<Result<Vec<_>>>()?;
    store.write(move |tx| {
        items
            .iter()
            .map(|item| item.install(tx, item::ExpectedRevision::New))
            .collect()
    })
}

fn declare_fields(store: &Store) -> Result<()> {
    let ids = store.read(|tx| {
        Ok(tx
            .prepare("SELECT uuid FROM item WHERE type='property' AND state='active' ORDER BY id")?
            .query_map([], |row| row.get::<_, String>(0))?
            .collect::<rusqlite::Result<Vec<_>>>()?)
    })?;
    for id in ids {
        store.write(move |tx| {
            let header = item::read_header(tx, &id)?.ok_or(Error::NotFound)?;
            let content = crate::store::body::read(tx, header.id)?;
            fields::declare(tx, header.id, &content)
        })?;
    }
    Ok(())
}

struct Projection {
    id: i64,
    value: Value,
    facts: projections::Prepared,
    fts: fts::Prepared,
}

struct ProjectionSource {
    id: i64,
    header: String,
    content: String,
}

impl ProjectionSource {
    fn prepare(self) -> Result<Projection> {
        let mut value: Value = serde_json::from_str(&self.header)?;
        value["content"] = serde_json::from_str(&self.content)?;
        let facts = projections::Prepared::new(&value)?;
        let fts = fts::Prepared::new(&facts.document);
        Ok(Projection {
            id: self.id,
            value,
            facts,
            fts,
        })
    }
}

fn project_items(
    store: &Store,
    workers: &ThreadPool,
    batches: &[Vec<i64>],
    item_count: usize,
    initial_checkpoint: bool,
    progress: &mut impl FnMut(&str, usize, usize),
) -> Result<()> {
    // All canonical identities are now stable. Referenced items outside the
    // import still acquire placeholder identities through the normal writer.
    let references = Arc::new(store.read_snapshot(|tx| {
        Ok(tx
            .prepare("SELECT uuid,id FROM item")?
            .query_map([], |row| {
                Ok((row.get::<_, String>(0)?, row.get::<_, i64>(1)?))
            })?
            .collect::<rusqlite::Result<HashMap<_, _>>>()?)
    })?);
    let mut processed = 0;
    for ids in batches {
        // Read each batch in one snapshot, then parse and project its immutable
        // rows on the worker pool without holding a SQLite reader or writer.
        let sources = store.read(|tx| {
            let mut read = tx.prepare_cached(
                "SELECT i.header_json,b.content_json FROM item i JOIN item_body b ON b.item_id=i.id WHERE i.id=?1",
            )?;
            ids.iter().map(|&id| {
                let (header, content) = read.query_row([id], |row| Ok((row.get(0)?, row.get(1)?)))?;
                Ok(ProjectionSource { id, header, content })
            }).collect::<Result<Vec<_>>>()
        })?;
        let pending: Vec<_> = workers.install(|| {
            sources
                .into_par_iter()
                .map(ProjectionSource::prepare)
                .collect()
        });
        flush_projections(
            store,
            pending.into_iter().collect::<Result<_>>()?,
            Arc::clone(&references),
            initial_checkpoint,
        )?;
        processed += ids.len();
        progress("Building search and relationships", processed, item_count);
    }
    Ok(())
}

fn flush_projections(
    store: &Store,
    pending: Vec<Projection>,
    references: Arc<HashMap<String, i64>>,
    initial_checkpoint: bool,
) -> Result<()> {
    store.write(move |tx| {
        for projection in pending {
            let id = projection.id;
            let meta = projection.value["meta"]
                .as_object()
                .ok_or_else(|| Error::Invalid("Item has no metadata.".to_owned()))?;
            fields::replace(tx, id, meta, None)?;
            projection
                .facts
                .install_with_references(tx, id, Some(&references))?;
            projection.fts.install(tx, id)?;
            relations::validate(tx, &projection.value, &projection.facts.document)?;
            super::super::theme_packages::require_reference(tx, &projection.value)?;
            if initial_checkpoint {
                git::mark_item_dirty(
                    tx,
                    &projection.facts.document.id,
                    &projection.facts.document.revision,
                    1,
                )?;
            }
        }
        Ok(())
    })
}

fn install_mappings(
    source: &impl Source,
    store: &Store,
    root: &Path,
    paths: &[String],
    progress: &mut impl FnMut(&str, usize, usize),
) -> Result<()> {
    let repo = checkpoints::open(root).map_err(|error| Error::Invalid(error.to_string()))?;
    let mut pending = Vec::new();
    let mut bytes = 0;
    for (offset, path) in paths.iter().enumerate() {
        if path.starts_with("items/") {
            continue;
        }
        checkpoints::validate_path(path).map_err(|error| Error::Invalid(error.to_string()))?;
        let mapping = if let Some((_, bucket)) = edge_files::parse_path(path) {
            let raw = source.read_json(path)?;
            bytes += raw.len();
            Mapping::Edges(
                edge_files::decode(&raw, &bucket)
                    .map_err(|error| Error::Invalid(format!("{path}: {error}")))?,
            )
        } else if checkpoints::validate_record_path(path).is_ok() {
            let raw = source.read_json(path)?;
            bytes += raw.len();
            Mapping::Record(serde_json::from_slice(&raw)?)
        } else {
            let asset = checkpoints::install_asset(&repo, &mut source.open_asset(path)?)
                .map_err(|error| Error::Invalid(format!("Cannot install {path}: {error}")))?;
            Mapping::Asset(asset)
        };
        pending.push((path.clone(), mapping));
        if pending.len() >= BATCH_ITEMS || bytes >= BATCH_BYTES {
            flush_mappings(store, std::mem::take(&mut pending))?;
            bytes = 0;
        }
        progress("Verifying project assets", offset + 1, paths.len());
    }
    flush_mappings(store, pending)
}

enum Mapping {
    Record(Value),
    /// An edge file's edges, installed after every item.
    Edges(std::collections::BTreeSet<edge_files::Edge>),
    Asset(checkpoints::VerifiedAsset),
}

fn flush_mappings(store: &Store, pending: Vec<(String, Mapping)>) -> Result<()> {
    if pending.is_empty() {
        return Ok(());
    }
    store.write(move |tx| {
        let mut owner_id = tx.prepare_cached("SELECT id FROM item WHERE uuid=?1")?;
        for (path, mapping) in pending {
            match mapping {
                Mapping::Record(value) => {
                    git::put_record(tx, &path, &value, &Uuid::now_v7().to_string(), 1)?;
                }
                Mapping::Edges(value) => {
                    edges::install(tx, &path, Some(&value))?;
                    git::mark_relation(tx, &path, 1)?;
                }
                Mapping::Asset(asset) => {
                    let owner = if path.starts_with("assets/") {
                        let uuid = path.split('/').nth(2).ok_or_else(|| {
                            Error::Invalid("Attachment owner is missing.".to_owned())
                        })?;
                        Some(
                            owner_id
                                .query_row([uuid], |row| row.get::<_, i64>(0))
                                .optional()?
                                .ok_or_else(|| {
                                    Error::Invalid("Attachment owner does not exist.".to_owned())
                                })?,
                        )
                    } else {
                        None
                    };
                    git::put_asset(tx, &path, owner, &asset, 1)?;
                }
            }
        }
        Ok(())
    })
}

fn finish(store: &Store, config: &Value, head: Option<&str>) -> Result<()> {
    let config = config.clone();
    let head = head.map(str::to_owned);
    store.write(move |tx| {
        let stored = project::read_config(tx)?;
        if stored != config {
            return Err(Error::Invalid(
                "Project configuration changed during import.".to_owned(),
            ));
        }
        crate::store::folders::require_all_notes(tx)?;
        if head.is_some() {
            tx.execute("DELETE FROM dirty_path", [])?;
        }
        tx.execute(
            "UPDATE project_state SET generation=1,change_floor=1,change_epoch=?1",
            [Uuid::now_v7().to_string()],
        )?;
        tx.execute("UPDATE git_state SET expected_head=?1", [head])?;
        Ok(())
    })
}
