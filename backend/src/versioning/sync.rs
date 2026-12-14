// SPDX-License-Identifier: MPL-2.0
// Copyright (c) 2023–2026 BluInk
//! Provider-neutral synchronization. Fetch/merge preparation holds no canonical
//! mutation gate; acceptance reuses the durable restore publication journal.
use super::{History, Result, failure, repository, transport};
use crate::store::io;
use git2::{Oid, Repository};
use std::collections::BTreeMap;

type Files = BTreeMap<String, Oid>;

const PENDING: &str = "refs/bluink/pending/sync";

mod assets;
mod candidate;
mod cloning;
mod decisions;
mod exchange;
pub(crate) mod model;
mod packages;
mod publication;
mod state;
pub(super) use state::origin;
#[cfg(test)]
mod tests;
mod theme_dependencies;
pub(crate) mod validation;

#[derive(Default)]
pub(super) struct Progress {
    phase: Option<String>,
    error: Option<super::Error>,
    last_automatic_attempt: Option<std::time::Instant>,
    observed_destination: bool,
    remote_head: Option<Oid>,
}

pub(crate) struct Prepared {
    pub(crate) previous: Oid,
    pub(crate) candidate: Oid,
    generation: i64,
    origin: Option<String>,
    remote_head: Option<Oid>,
    tags: BTreeMap<String, Oid>,
}

impl History {
    pub(crate) fn claim_automatic_sync(&self) -> Result<bool> {
        let repo = crate::versioning::checkpoints::open(&self.root)?;
        let Some(origin) = state::origin(&repo)? else {
            return Ok(false);
        };
        if matches!(
            transport::Remote::parse(&origin)?,
            transport::Remote::Network(_)
        ) && self.exchange_for(&origin, None)?.access.is_none()
        {
            return Ok(false);
        }
        let mut progress = self
            .sync_state
            .lock()
            .map_err(|_| failure("Sync state lock was poisoned"))?;
        if progress
            .error
            .as_ref()
            .is_some_and(|error| error.state == "authentication_failed")
        {
            return Ok(false);
        }
        let now = std::time::Instant::now();
        if progress
            .last_automatic_attempt
            .is_some_and(|at| now.duration_since(at) < std::time::Duration::from_mins(1))
        {
            return Ok(false);
        }
        let receipt = state::read_receipt(&repo)?;
        let status = self.status()?;
        let due = self.due()?
            || (!status.dirty
                && (receipt.head != status.head
                    || progress.last_automatic_attempt.is_none_or(|at| {
                        now.duration_since(at) >= std::time::Duration::from_mins(5)
                    })));
        if due {
            progress.last_automatic_attempt = Some(now);
        }
        drop(progress);
        Ok(due)
    }
    pub(crate) fn prepare_sync(&self) -> Result<Prepared> {
        self.sync_phase("Fetching")?;
        let repo = crate::versioning::checkpoints::open(&self.root)?;
        let _transfer = transfer_lock(&repo)?;
        let serial = self
            .serial
            .lock()
            .map_err(|_| failure("History worker lock was poisoned"))?;
        let process = git_lock(&repo)?;
        let origin =
            state::origin(&repo)?.ok_or_else(|| failure("Choose a sync destination first"))?;
        let remote = transport::Remote::parse(&origin)?;
        let exchange = self.exchange_for(&origin, None)?;
        self.checkpoint_locked(&repo)
            .map_err(|e| e.classified("checkpoint_failed"))?;
        let head = repository::head(&repo)?.ok_or_else(|| failure("Project has no checkpoint"))?;
        let generation = self.content_generation()?;
        drop(process);
        drop(serial);
        let incoming = transport::fetch(&repo, &remote, &exchange).map_err(|e| {
            e.classified(if matches!(remote, transport::Remote::Local(_)) {
                "destination_unavailable"
            } else {
                "offline"
            })
        })?;
        let _serial = self
            .serial
            .lock()
            .map_err(|_| failure("History worker lock was poisoned"))?;
        let _process = git_lock(&repo)?;
        transport::keep_incoming(&repo, &incoming)?;
        publication::confirm(&repo, self.canonical()?.as_ref(), &origin, &incoming)?;
        if repository::head(&repo)? != Some(head) {
            return Err(failure("Local history changed while fetching. Try again.")
                .classified("local_changed"));
        }
        self.record_remote_head(incoming.head)?;
        check_remote_history(&repo, &origin, incoming.head)?;
        if let Some(other) = incoming.head
            && other != head
            && !repo.graph_descendant_of(head, other)?
            && validation::config_at(&repo, other)?["id"]
                != validation::config_at(&repo, head)?["id"]
        {
            retain_history(&repo, head)?;
            retain_history(&repo, other)?;
            return Err(failure(
                "Destination belongs to another project; both histories are preserved",
            )
            .classified("remote_changed"));
        }
        let (candidate, merged) = match incoming.head {
            None => (head, None),
            Some(other) => match self.merge_heads(&repo, head, other) {
                Ok(candidate) => candidate,
                Err(error) => {
                    retain_history(&repo, head)?;
                    retain_history(&repo, other)?;
                    return Err(error.classified("history_needs_repair"));
                }
            },
        };
        // Protect prepared objects while application publication waits for its
        // read barrier. Packing and restart cannot discard accepted candidates.
        repo.reference(PENDING, candidate, true, "Prepared sync")?;
        if candidate != head {
            validate_incoming(&repo, head, candidate, merged)?;
        }
        check_tags(&repo, &incoming.tags, candidate)?;
        Ok(Prepared {
            previous: head,
            candidate,
            generation,
            origin: Some(origin),
            remote_head: incoming.head,
            tags: incoming.tags,
        })
    }

    fn record_remote_head(&self, head: Option<Oid>) -> Result<()> {
        let mut progress = self
            .sync_state
            .lock()
            .map_err(|_| failure("Sync state lock was poisoned"))?;
        progress.observed_destination = true;
        progress.remote_head = head;
        drop(progress);
        Ok(())
    }

    /// Returns the candidate and, for a new merge, the head and candidate file
    /// maps it already built, so preparation need not walk both trees again.
    fn merge_heads(
        &self,
        repo: &Repository,
        head: Oid,
        other: Oid,
    ) -> Result<(Oid, Option<(Files, Files)>)> {
        if head == other || repo.graph_descendant_of(head, other)? {
            return Ok((head, None));
        }
        if repo.graph_descendant_of(other, head)? {
            return Ok((other, None));
        }
        let bases = repo.merge_bases(head, other)?;
        if bases.len() != 1 {
            return Err(failure(
                "History needs repair: a unique common ancestor is required. Both histories are preserved.",
            ));
        }
        let base = repository::files(repo, bases[0])?;
        let current = repository::files(repo, head)?;
        let incoming = repository::files(repo, other)?;
        // A divergent branch need not contain our newer decision records yet.
        // Validate its changes since our accepted common ancestor, then validate
        // the merged candidate against our accepted state before publication.
        super::restore::validate_changes(repo, &incoming, &base)?;
        self.sync_phase("Merging")?;
        let files = candidate::merge(
            repo,
            (bases[0], &base),
            (head, &current),
            (other, &incoming),
        )?;
        let changes = tree_changes(&current, &files);
        let tree = repository::changed_tree(repo, Some(head), &changes)?;
        let message = if changes.is_empty() {
            "Joined history".to_owned()
        } else {
            format!(
                "Merged changes: {}",
                super::checkpoint::change_summary(&changes)
            )
        };
        let commit = self.commit_with_parents(repo, &[head, other], tree, &message)?;
        Ok((commit, Some((current, files))))
    }

    pub(crate) fn apply_sync(&self, prepared: &Prepared) -> Result<()> {
        self.sync_phase("Applying changes")?;
        let _serial = self
            .serial
            .lock()
            .map_err(|_| failure("History worker lock was poisoned"))?;
        let repo = crate::versioning::checkpoints::open(&self.root)?;
        let _process = io::lock_file(&repo.path().join("bluink.lock"))
            .map_err(|error| failure(format!("{error:#}")))?;
        if state::origin(&repo)? != prepared.origin {
            return Err(failure("Sync destination changed during preparation"));
        }
        let local = tags(&repo)?;
        let mut additions = BTreeMap::new();
        for (name, oid) in &prepared.tags {
            match local.get(name) {
                Some(previous) if previous != oid => {
                    return Err(failure("A named version changed after sync preparation"));
                }
                Some(_) => {}
                None => {
                    additions.insert(name.clone(), *oid);
                }
            }
        }
        if prepared.candidate != prepared.previous || !additions.is_empty() {
            self.apply_sync_commit(
                &repo,
                prepared.previous,
                prepared.candidate,
                prepared.generation,
                &additions,
            )?;
        }
        crate::versioning::checkpoints::recover(&repo, self.canonical()?.as_ref())
    }

    pub(crate) fn push_sync(&self, prepared: &Prepared) -> Result<()> {
        self.publish_sync(
            prepared.origin.as_deref(),
            prepared.remote_head,
            &prepared.tags,
        )
    }

    pub(crate) fn push_on_close(&self) -> Result<()> {
        let _sync = match self.sync_serial.try_lock() {
            Ok(lock) => lock,
            Err(std::sync::TryLockError::WouldBlock) => {
                let _active = self
                    .sync_serial
                    .lock()
                    .map_err(|_| failure("Sync lock was poisoned"))?;
                return Ok(());
            }
            Err(std::sync::TryLockError::Poisoned(_)) => {
                return Err(failure("Sync lock was poisoned"));
            }
        };
        let repo = crate::versioning::checkpoints::open(&self.root)?;
        let Some(origin) = state::origin(&repo)? else {
            return Ok(());
        };
        self.publish_sync(Some(&origin), None, &BTreeMap::new())
    }

    fn publish_sync(
        &self,
        expected_origin: Option<&str>,
        remote_head: Option<Oid>,
        remote_tags: &BTreeMap<String, Oid>,
    ) -> Result<()> {
        self.sync_phase("Pushing")?;
        let repo = crate::versioning::checkpoints::open(&self.root)?;
        let _transfer = transfer_lock(&repo)?;
        let serial = self
            .serial
            .lock()
            .map_err(|_| failure("History worker lock was poisoned"))?;
        let process = git_lock(&repo)?;
        // Include saves made during preparation/application before attempting
        // the next push. A rejected merge remains a parent of this checkpoint.
        self.checkpoint_locked(&repo)?;
        let head = repository::head(&repo)?.ok_or_else(|| failure("Project has no checkpoint"))?;
        let origin = state::origin(&repo)?.ok_or_else(|| failure("No sync destination"))?;
        let remote = transport::Remote::parse(&origin)?;
        let exchange = self.exchange_for(&origin, None)?;
        if matches!(remote, transport::Remote::Network(_)) && exchange.access.is_none() {
            return Err(failure("Enter an access token for this repository.")
                .classified("access_token_required"));
        }
        let tags = tags(&repo)?;
        if expected_origin != Some(&origin) {
            return Err(failure("Sync destination changed. Try again.").classified("local_changed"));
        }
        let store = self.canonical()?;
        if Some(head) != remote_head || &tags != remote_tags {
            publication::record(&store, &origin, head, &tags)?;
            drop(process);
            drop(serial);
            transport::push(&repo, &remote, &exchange, head, &tags)?;
            let _serial = self
                .serial
                .lock()
                .map_err(|_| failure("History worker lock was poisoned"))?;
            let _process = git_lock(&repo)?;
            state::write_receipt(&repo, origin.clone(), head, &tags)?;
            publication::confirm(
                &repo,
                &store,
                &origin,
                &transport::Fetched {
                    head: Some(head),
                    tags,
                },
            )?;
            self.record_remote_head(Some(head))?;
            return release_pending(&repo, &store);
        }
        state::write_receipt(&repo, origin, head, &tags)?;
        self.record_remote_head(Some(head))?;
        release_pending(&repo, self.canonical()?.as_ref())
    }

    /// Called when a sync finishes, pushed or not. Failures leave the protection.
    pub(super) fn release_pending_sync(&self) -> Result<()> {
        let _serial = self
            .serial
            .lock()
            .map_err(|_| failure("History worker lock was poisoned"))?;
        let repo = crate::versioning::checkpoints::open(&self.root)?;
        let _process = io::lock_file(&repo.path().join("bluink.lock"))
            .map_err(|error| failure(format!("{error:#}")))?;
        release_pending(&repo, self.canonical()?.as_ref())
    }
}

pub(super) fn transfer_lock(repo: &Repository) -> Result<std::fs::File> {
    io::lock_file(&repo.path().join("bluink-transfer.lock"))
        .map_err(|error| failure(format!("{error:#}")))
}

pub(super) fn git_lock(repo: &Repository) -> Result<std::fs::File> {
    io::lock_file(&repo.path().join("bluink.lock")).map_err(|error| failure(format!("{error:#}")))
}

/// A merge reuses its file maps to validate the candidate against the accepted head.
fn validate_incoming(
    repo: &Repository,
    head: Oid,
    candidate: Oid,
    merged: Option<(Files, Files)>,
) -> Result<()> {
    let (current, files) = match merged {
        Some(maps) => maps,
        None => (
            repository::files(repo, head)?,
            repository::files(repo, candidate)?,
        ),
    };
    super::restore::validate_candidate(repo, &files, &current, false)
        .map_err(|e| e.classified("history_needs_repair"))
}

/// The pending ref keeps a prepared candidate reachable until it is published
/// or abandoned. A durable operation that still awaits recovery keeps it.
fn release_pending(repo: &Repository, store: &crate::store::Store) -> Result<()> {
    let recovering = store
        .read(|tx| Ok(!crate::store::git::pending_operations(tx)?.is_empty()))
        .map_err(|error| failure(error.to_string()))?;
    if !recovering && let Ok(mut reference) = repo.find_reference(PENDING) {
        reference.delete()?;
    }
    Ok(())
}

fn tree_changes(
    before: &BTreeMap<String, Oid>,
    after: &BTreeMap<String, Oid>,
) -> BTreeMap<String, Option<Oid>> {
    before
        .keys()
        .chain(after.keys())
        .filter(|path| before.get(*path) != after.get(*path))
        .map(|path| (path.clone(), after.get(path).copied()))
        .collect()
}

fn check_remote_history(repo: &Repository, origin: &str, incoming: Option<Oid>) -> Result<()> {
    let receipt = state::read_receipt(repo)?;
    if receipt.origin != origin {
        return Ok(());
    }
    let Some(previous) = receipt.head else {
        return Ok(());
    };
    let previous = Oid::from_str(&previous)?;
    if let Some(head) = incoming
        && (head == previous || repo.graph_descendant_of(head, previous)?)
    {
        return Ok(());
    }
    retain_history(repo, previous)?;
    if let Some(incoming) = incoming {
        retain_history(repo, incoming)?;
    }
    Err(
        failure("The destination history was rewritten or removed. Both histories are preserved.")
            .classified("remote_changed"),
    )
}

fn tags(repo: &Repository) -> Result<BTreeMap<String, Oid>> {
    repo.references_glob("refs/tags/bluink/versions/*")?
        .map(|reference| {
            let reference = reference?;
            Ok((
                reference.name()?.into(),
                reference
                    .target()
                    .ok_or_else(|| failure("Named version must be a direct reference"))?,
            ))
        })
        .collect()
}

fn retain_history(repo: &Repository, id: Oid) -> Result<()> {
    let name = format!("refs/bluink/recovery/{id}");
    match repo.refname_to_id(&name) {
        Ok(current) if current == id => Ok(()),
        Ok(_) => Err(failure(
            "A history recovery reference changed outside Bluink",
        )),
        Err(error) if error.code() == git2::ErrorCode::NotFound => {
            repo.reference(&name, id, false, "Preserved sync history")?;
            Ok(())
        }
        Err(error) => Err(error.into()),
    }
}

fn check_tags(repo: &Repository, incoming: &BTreeMap<String, Oid>, candidate: Oid) -> Result<()> {
    if incoming.is_empty() {
        return Ok(());
    }
    let config = validation::config_at(repo, candidate)?;
    for (name, oid) in incoming {
        match repo.refname_to_id(name) {
            Ok(previous) if previous != *oid => {
                return Err(failure(
                    "A named version differs on the destination; neither copy was replaced",
                ));
            }
            Ok(_) => {}
            Err(error) if error.code() == git2::ErrorCode::NotFound => {
                super::history::named_tag(
                    repo,
                    name,
                    &repo.find_tag(*oid)?,
                    config["id"].as_str(),
                )?;
            }
            Err(error) => return Err(error.into()),
        }
    }
    Ok(())
}

fn install_tags(repo: &Repository, incoming: &BTreeMap<String, Oid>) -> Result<()> {
    for (name, oid) in incoming {
        match repo.refname_to_id(name) {
            Ok(existing) if existing != *oid => {
                return Err(failure(
                    "A named version differs on the destination; neither copy was replaced",
                ));
            }
            Ok(_) => {}
            Err(error) if error.code() == git2::ErrorCode::NotFound => {
                repo.reference(name, *oid, false, "Received named version")?;
            }
            Err(error) => return Err(error.into()),
        }
    }
    Ok(())
}
