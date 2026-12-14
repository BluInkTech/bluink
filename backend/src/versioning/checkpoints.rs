// SPDX-License-Identifier: MPL-2.0
// Copyright (c) 2023–2026 BluInk

//! Dirty SQLite sources become immutable Git objects in a bare repository,
//! read in one snapshot. Ref CAS precedes a durable acknowledgement; no
//! worktree or Git index participates.

use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    path::Path,
};

use git2::{Oid, Repository, RepositoryInitOptions};

use crate::{
    domain::project::canonical_json,
    store::{self, git},
};

use super::{Result, failure, local_assets, repository};

pub(crate) const DIRECTORY: &str = "history.git";
mod backup;
pub(crate) use super::local_assets::digest_hex;
pub(super) mod delta;
pub(crate) mod history;
pub(crate) mod portable;
pub(crate) use backup::{HistoryCopy, copy_pinned_history};

pub(crate) struct VerifiedAsset(local_assets::Identity);

impl VerifiedAsset {
    pub(crate) fn oid(&self) -> &str {
        self.0.identity().0
    }
    pub(crate) fn size(&self) -> u64 {
        self.0.identity().1
    }
}

pub(crate) fn validate_path(path: &str) -> Result<()> {
    repository::tracked(path)
        .map(|_| ())
        .ok_or_else(|| failure("Path is outside the portable project format"))
}

#[expect(
    clippy::case_sensitive_file_extension_comparisons,
    reason = "Portable Git paths have case-sensitive extensions on every host"
)]
pub(crate) fn validate_record_path(path: &str) -> Result<()> {
    let theme_json = path.starts_with("themes/")
        && path.ends_with(".json")
        && repository::tracked(path) == Some(repository::Kind::Text);
    if !(repository::tracked(path) == Some(repository::Kind::Json) || theme_json)
        || path.starts_with("items/")
    {
        return Err(failure(
            "Small project records require a supported JSON path",
        ));
    }
    Ok(())
}

pub(crate) fn validate_asset_path(path: &str) -> Result<()> {
    validate_path(path)?;
    if !(path.starts_with("assets/")
        || path.starts_with("themes/")
        || path.starts_with("decision-assets/"))
    {
        return Err(failure("Attachments require an owner asset or theme path"));
    }
    Ok(())
}

/// Current mappings already refer to verified immutable bytes. Streaming checks
/// the confined path, regular file and declared size before opening its range.
pub(crate) fn available_asset_path(
    root: &Path,
    oid: &str,
    size: u64,
) -> Result<std::path::PathBuf> {
    local_assets::Identity::from_identity(oid, size)?.stored_path(open(root)?.path())
}

pub(crate) fn install_asset(repo: &Repository, file: &mut fs::File) -> Result<VerifiedAsset> {
    Ok(VerifiedAsset(local_assets::capture(repo.path(), file)?))
}

pub(crate) fn install_asset_bytes(root: &Path, bytes: &[u8]) -> Result<VerifiedAsset> {
    let repo = open(root)?;
    Ok(VerifiedAsset(local_assets::capture_bytes(
        repo.path(),
        bytes,
    )?))
}

pub(crate) fn copy_verified_asset(
    repo: &Repository,
    oid: &str,
    size: u64,
    output: &mut fs::File,
) -> Result<()> {
    local_assets::Identity::from_identity(oid, size)?.copy_verified(repo.path(), output)
}

pub(crate) fn open(root: &Path) -> Result<Repository> {
    let directory = root.join(DIRECTORY);
    let metadata = fs::symlink_metadata(&directory)?;
    if !metadata.is_dir() || metadata.file_type().is_symlink() {
        return Err(failure(
            "Project history must be a real bare repository directory",
        ));
    }
    let repo = Repository::open_bare(directory)?;
    if !repo.is_bare()
        || repo.workdir().is_some()
        || repo.find_reference("HEAD")?.symbolic_target()? != Some(repository::BRANCH)
    {
        return Err(failure("Project history must be bare and remain on main"));
    }
    Ok(repo)
}

pub(crate) fn initialize(root: &Path) -> Result<()> {
    let directory = root.join(DIRECTORY);
    let repo = if directory.try_exists()? {
        open(root)?
    } else {
        let mut options = RepositoryInitOptions::new();
        options
            .bare(true)
            .initial_head("main")
            .external_template(false);
        Repository::init_opts(directory, &options)?
    };
    repo.config()?.set_bool("core.fsyncObjectFiles", true)?;
    repo.config()?.set_bool("core.autocrlf", false)?;
    Ok(())
}

fn database<T>(result: store::Result<T>) -> Result<T> {
    result.map_err(|error| failure(error.to_string()))
}

/// Caller holds the history lease and has just checkpointed. Recovery installs
/// the new tag in the history projection.
pub(super) fn name_head(
    repo: &Repository,
    store: &store::Store,
    request: &super::model::NamedVersionRequest,
) -> Result<super::model::NamedVersion> {
    let head = repository::head(repo)?.ok_or_else(|| failure("Project has no checkpoints"))?;
    let project = database(store.read(crate::store::project::read_config))?;
    let named = super::history::write_named_tag(
        repo,
        head,
        request,
        project["id"]
            .as_str()
            .ok_or_else(|| failure("Project has no identity"))?,
    )?;
    recover(repo, store)?;
    Ok(named)
}

/// Caller holds the cross-process history lease. A crash before CAS retries it;
/// a crash after CAS acknowledges the already-published exact candidate. Any
/// unexpected tip is retained and reported instead of overwritten.
pub(crate) fn recover(repo: &Repository, store: &store::Store) -> Result<()> {
    let operations = database(store.read(git::pending_operations))?;
    for operation in operations {
        let project = database(store.read(|tx| {
            Ok(tx.query_row::<String, _, _>(
                "SELECT project_uuid FROM project_state",
                [],
                |row| row.get(0),
            )?)
        }))?;
        for (name, oid) in &operation.references {
            let oid = Oid::from_str(oid)?;
            super::history::named_tag(repo, name, &repo.find_tag(oid)?, Some(&project))?;
            match repo.refname_to_id(name) {
                Ok(existing) if existing != oid => {
                    return Err(failure(
                        "A named version differs from its pending publication; both copies were retained",
                    ));
                }
                Err(error) if error.code() != git2::ErrorCode::NotFound => return Err(error.into()),
                _ => {}
            }
        }
        let observed = repository::head(repo)?.map(|oid| oid.to_string());
        if observed == operation.expected_head {
            let previous = operation
                .expected_head
                .as_deref()
                .map(Oid::from_str)
                .transpose()?;
            repository::publish_ref(repo, previous, Oid::from_str(&operation.candidate_head)?)?;
        } else if observed.as_deref() != Some(operation.candidate_head.as_str()) {
            return Err(failure(
                "Git history moved outside its prepared operation; all tips were retained",
            ));
        }
        for (name, oid) in &operation.references {
            if repo.find_reference(name).is_err() {
                repo.reference(
                    name,
                    Oid::from_str(oid)?,
                    false,
                    "Complete named version publication",
                )?;
            }
        }
        let projection = history::prepare(repo, store)?;
        let candidate = operation.candidate_head.clone();
        database(store.write(move |transaction| {
            if let Some(projection) = &projection {
                git::history::install(transaction, projection)?;
            }
            git::acknowledge(transaction, &operation, &candidate)
        }))?;
    }
    let expected = database(store.read(git::expected_head))?;
    if repository::head(repo)?.map(|oid| oid.to_string()) != expected {
        return Err(failure(
            "Git history does not match the acknowledged database head",
        ));
    }
    if let Some(projection) = history::prepare(repo, store)? {
        database(store.write(move |transaction| git::history::install(transaction, &projection)))?;
    }
    Ok(())
}

struct Built {
    capture: git::Capture,
    objects: BTreeMap<String, Option<Oid>>,
    items: BTreeSet<String>,
}

/// The dirty sources as one snapshot sees them, written as Git objects.
/// `None` when nothing is dirty and a checkpoint already exists.
fn build(
    repo: &Repository,
    transaction: &rusqlite::Transaction<'_>,
    head: Option<Oid>,
    expected: Option<&str>,
    packed: &mut super::packing::ObjectWriter<'_, '_>,
) -> Result<Option<Built>> {
    let capture = database(git::capture(transaction, expected))?;
    if capture.paths.is_empty() && head.is_some() {
        return Ok(None);
    }
    let mut objects = BTreeMap::new();
    if head.is_none() {
        // Through the writer: while it is open, objects written any other way
        // stay in memory and are lost.
        objects.insert(
            ".gitattributes".to_owned(),
            Some(packed.blob(repository::ATTRIBUTES)?),
        );
        objects.insert(
            ".gitignore".to_owned(),
            Some(packed.blob(repository::IGNORE)?),
        );
    }
    let previous = head.map(|id| repo.find_commit(id)?.tree()).transpose()?;
    let mut items = BTreeSet::new();
    for (path, _) in &capture.paths {
        validate_path(path)?;
        let object = match database(git::captured_source(transaction, path))? {
            git::CapturedSource::Deleted => None,
            git::CapturedSource::Json(value) => {
                Some(packed.blob(&canonical_json::to_vec(&value)?)?)
            }
            git::CapturedSource::Text(bytes) => Some(packed.blob(&bytes)?),
            git::CapturedSource::Asset { oid, size } => {
                let asset = local_assets::Identity::from_identity(&oid, size)?;
                let mut bytes = Vec::new();
                asset.copy_verified(repo.path(), &mut bytes)?;
                let object = packed.blob(&bytes)?;
                if let Some(expected) = path.strip_prefix("decision-assets/")
                    && object.to_string() != expected
                {
                    return Err(failure(
                        "Decision attachment path does not match its Git object",
                    ));
                }
                Some(object)
            }
        };
        let old = if let Some(tree) = &previous {
            match tree.get_path(Path::new(path)) {
                Ok(entry) => Some((entry.id(), entry.filemode())),
                Err(error) if error.code() == git2::ErrorCode::NotFound => None,
                Err(error) => return Err(error.into()),
            }
        } else {
            None
        };
        if old == object.map(|oid| (oid, 0o100_644)) {
            continue;
        }
        if let Some(id) = history::owner(path) {
            items.insert(id.to_owned());
        }
        objects.insert(path.clone(), object);
    }
    Ok(Some(Built {
        capture,
        objects,
        items,
    }))
}

fn commit_checkpoint(
    repo: &Repository,
    head: Option<Oid>,
    tree: Oid,
    device_id: &str,
) -> Result<Oid> {
    let parent = head.map(|oid| repo.find_commit(oid)).transpose()?;
    if let Some(parent) = parent.as_ref().filter(|commit| commit.tree_id() == tree) {
        return Ok(parent.id());
    }
    let signature = git2::Signature::now("Bluink", "local@bluink.invalid")?;
    let message = format!("Saved project changes\n\nBluink-Device: {device_id}\n");
    Ok(repo.commit(
        None,
        &signature,
        &signature,
        &message,
        &repo.find_tree(tree)?,
        &parent.iter().collect::<Vec<_>>(),
    )?)
}

/// The versioning worker already owns the process lease and serial lock.
pub(super) fn checkpoint_locked(
    repo: &Repository,
    store: &store::Store,
    device_id: &str,
) -> Result<Option<Oid>> {
    recover(repo, store)?;
    // This device's writing since its last checkpoint joins this one as an
    // immutable stats record, an ordinary dirty path from here on.
    database(store.write(|transaction| {
        store::activity::seal(transaction, jiff::Timestamp::now()).map(|_| ())
    }))?;
    let head = repository::head(repo)?;
    let expected = head.map(|oid| oid.to_string());
    let odb = repo.odb()?;
    let mut packed = super::packing::ObjectWriter::new(repo, &odb, head.is_none())?;
    // One read snapshot lists the dirty paths and reads each source while its
    // object is written, so a large first checkpoint is never held in memory
    // and saves made meanwhile stay dirty for the next one.
    let built = database(store.read_snapshot(|transaction| {
        Ok(build(
            repo,
            transaction,
            head,
            expected.as_deref(),
            &mut packed,
        ))
    }))?;
    let Some(Built {
        capture,
        objects,
        items,
    }) = built?
    else {
        // The writer redirects this repository's objects to memory until it
        // finishes, so it must finish even when nothing was written.
        packed.finish()?;
        return Ok(head);
    };
    let tree = repository::changed_tree_recording(repo, head, &objects, &mut |oid| {
        packed.record(oid).map(|_| ())
    })?;
    let candidate = commit_checkpoint(repo, head, tree, device_id)?;
    packed.record(candidate)?;
    packed.finish()?;
    let candidate_text = candidate.to_string();
    let history = if head == Some(candidate) {
        None
    } else {
        Some(history::commit_facts(&repo.find_commit(candidate)?, items)?)
    };
    database(store.write(move |transaction| {
        if let Some(history) = history {
            git::history::install_commit(transaction, &history)?;
        }
        git::prepare_checkpoint(transaction, &capture, &candidate_text)
    }))?;
    // Recovery is also the normal publication path, so interrupted publication
    // never relies on a second implementation of its state transitions.
    recover(repo, store)?;
    Ok(Some(candidate))
}
