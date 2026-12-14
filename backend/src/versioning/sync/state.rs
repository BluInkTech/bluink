// SPDX-License-Identifier: MPL-2.0
// Copyright (c) 2023–2026 BluInk
use super::{Progress, model::*};
use crate::store::io;
use crate::versioning::{History, Result, failure, repository, transport};
use serde::{Deserialize, Serialize};

#[derive(Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(super) struct Receipt {
    pub(super) origin: String,
    pub(super) head: Option<String>,
    exchanged_at: Option<String>,
    tags: std::collections::BTreeMap<String, String>,
}

impl History {
    pub(crate) fn sync_status(&self) -> Result<SyncStatus> {
        let repo = crate::versioning::checkpoints::open(&self.root)?;
        let origin = origin(&repo)?;
        let outside = match self.check_status_head(&repo) {
            Ok(()) => None,
            Err(error) if error.state == "changed_outside_bluink" => Some(error),
            Err(error) => return Err(error),
        };
        let receipt = if origin.is_some() {
            read_receipt(&repo)?
        } else {
            Receipt::default()
        };
        let tag_match = origin.as_ref() == Some(&receipt.origin)
            && tag_names(&super::tags(&repo)?) == receipt.tags;
        let progress = self
            .sync_state
            .lock()
            .map_err(|_| failure("Sync state lock was poisoned"))?;
        let status = self.history_status_at(&repo)?;
        let head = status.head.clone();
        let synced = tag_match && receipt.head == head && !status.dirty;
        let unconfirmed = self.upload_unconfirmed(origin.as_deref())?;
        let state = if outside.is_some() {
            "changed_outside_bluink"
        } else if origin.is_none() {
            "local_only"
        } else if progress.phase.is_some() {
            "syncing"
        } else if let Some(error) = &progress.error {
            error.state
        } else if unconfirmed {
            "upload_unconfirmed"
        } else if self.access_required(origin.as_deref())? {
            "access_token_required"
        } else if status.error.is_some() {
            "checkpoint_failed"
        } else if synced {
            "synced"
        } else if status.dirty {
            "saved"
        } else if head.is_some() {
            "checkpointed"
        } else {
            "ready"
        };
        let phase = progress.phase.clone();
        let error = outside
            .as_ref()
            .or(progress.error.as_ref())
            .map(ToString::to_string)
            .or_else(|| status.error.clone());
        let last_synced_head = (origin.as_ref() == Some(&receipt.origin))
            .then(|| receipt.head.clone())
            .flatten();
        let remote_head = if progress.observed_destination {
            progress.remote_head.map(|id| id.to_string())
        } else {
            last_synced_head.clone()
        };
        drop(progress);
        let mut recovery_refs = Vec::new();
        if matches!(state, "history_needs_repair" | "remote_changed") {
            let tips: std::collections::BTreeSet<_> =
                [head.as_ref(), remote_head.as_ref(), receipt.head.as_ref()]
                    .into_iter()
                    .flatten()
                    .collect();
            for tip in tips {
                let name = format!("refs/bluink/recovery/{tip}");
                match repo.refname_to_id(&name) {
                    Ok(id) => recovery_refs.push(RecoveryRef {
                        name,
                        commit: id.to_string(),
                    }),
                    Err(e) if e.code() == git2::ErrorCode::NotFound => {}
                    Err(e) => return Err(e.into()),
                }
            }
        }
        let last_exchange_at = (origin.as_ref() == Some(&receipt.origin))
            .then_some(receipt.exchanged_at)
            .flatten();
        Ok(SyncStatus {
            origin,
            state: state.into(),
            phase,
            error,
            head,
            last_synced_head,
            last_checkpoint_at: status.last_checkpoint_at,
            last_exchange_at,
            decisions: 0, // Application fills this from the current index.
            recovery_refs,
            remote_head,
        })
    }

    fn upload_unconfirmed(&self, destination: Option<&str>) -> Result<bool> {
        let Some(destination) = destination else {
            return Ok(false);
        };
        self.canonical()?.read(|tx| {
            Ok(tx.query_row("SELECT EXISTS(SELECT 1 FROM push_run WHERE destination=?1 AND phase IN ('staging','publishing'))", [destination], |row| row.get(0))?)
        }).map_err(|error| failure(error.to_string()))
    }

    fn access_required(&self, destination: Option<&str>) -> Result<bool> {
        let Some(destination) = destination else {
            return Ok(false);
        };
        Ok(matches!(
            transport::Remote::parse(destination),
            Ok(transport::Remote::Network(_))
        ) && self
            .access
            .lock()
            .map_err(|_| failure("Access token lock was poisoned"))?
            .as_ref()
            .is_none_or(|(configured, _)| configured != destination))
    }

    pub(crate) fn configure_sync(&self, request: &ConfigureSync) -> Result<SyncStatus> {
        let _sync = self
            .sync_serial
            .lock()
            .map_err(|_| failure("Sync lock was poisoned"))?;
        let repo = crate::versioning::checkpoints::open(&self.root)?;
        let _transfer = super::transfer_lock(&repo)?;
        if let Some(url) = &request.origin {
            let remote = transport::Remote::parse(url)?;
            if request.create.unwrap_or(false) {
                remote.initialize()?;
            }
            let exchange = self.exchange_for(url, request.access.as_ref())?;
            if matches!(remote, transport::Remote::Network(_)) && exchange.access.is_none() {
                return Err(failure(
                    "Enter an access token and confirm the repository is private.",
                ));
            }
            let fetched = transport::fetch(&repo, &remote, &exchange)?;
            let _process = super::git_lock(&repo)?;
            let old_origin = origin(&repo)?;
            if let Some(head) = fetched.head {
                let incoming = super::validation::config_at(&repo, head)?;
                let current = self
                    .canonical()?
                    .read(crate::store::project::read_config)
                    .map_err(|error| failure(error.to_string()))?;
                // Another project, or this one without shared history, is joined
                // from the command line into a project of its own.
                let join = format!(
                    "To write in it on this device, run bluink sync clone \"{url}\" <new folder>, then close Bluink and start it with bluink -P <new folder>."
                );
                if incoming["id"] != current["id"] {
                    return Err(failure(format!(
                        "The destination holds another project. {join}"
                    )));
                }
                let local = repository::head(&repo)?
                    .ok_or_else(|| failure("Create a checkpoint before connecting"))?;
                repo.merge_base(local, head).map_err(|_| {
                    failure(format!(
                        "The destination holds this project without its shared history. {join}"
                    ))
                })?;
            }
            if old_origin.is_some() {
                repo.remote_set_url("origin", url)?;
            } else {
                repo.remote("origin", url)?;
            }
            *self
                .access
                .lock()
                .map_err(|_| failure("Access token lock was poisoned"))? =
                exchange.access.map(|access| (url.clone(), access));
        } else if origin(&repo)?.is_some() {
            let _process = super::git_lock(&repo)?;
            repo.remote_delete("origin")?;
            *self
                .access
                .lock()
                .map_err(|_| failure("Access token lock was poisoned"))? = None;
        }
        *self
            .sync_state
            .lock()
            .map_err(|_| failure("Sync state lock was poisoned"))? = Progress::default();
        self.sync_status()
    }

    pub(in crate::versioning) fn sync_phase(&self, phase: &str) -> Result<()> {
        let mut progress = self
            .sync_state
            .lock()
            .map_err(|_| failure("Sync state lock was poisoned"))?;
        progress.phase = Some(phase.into());
        progress.error = None;
        drop(progress);
        Ok(())
    }

    pub(crate) fn finish_sync(
        &self,
        error: Option<crate::versioning::Error>,
    ) -> Result<SyncStatus> {
        let mut progress = self
            .sync_state
            .lock()
            .map_err(|_| failure("Sync state lock was poisoned"))?;
        progress.phase = None;
        progress.error = error;
        drop(progress);
        if let Err(error) = self.release_pending_sync() {
            tracing::warn!(operation = "sync.finish", error = %error, "Prepared sync candidate remains protected");
        }
        self.sync_status()
    }
}

pub(in crate::versioning) fn origin(repo: &git2::Repository) -> Result<Option<String>> {
    match repo.find_remote("origin") {
        Ok(remote) => Ok(Some(remote.url()?.to_owned())),
        Err(error) if error.code() == git2::ErrorCode::NotFound => Ok(None),
        Err(error) => Err(error.into()),
    }
}

pub(super) fn read_receipt(repo: &git2::Repository) -> Result<Receipt> {
    match std::fs::read(repo.path().join("bluink-sync.json")) {
        Ok(bytes) => Ok(serde_json::from_slice(&bytes)?),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(Receipt::default()),
        Err(error) => Err(error.into()),
    }
}

fn tag_names(
    tags: &std::collections::BTreeMap<String, git2::Oid>,
) -> std::collections::BTreeMap<String, String> {
    tags.iter()
        .map(|(name, oid)| (name.clone(), oid.to_string()))
        .collect()
}

pub(super) fn write_receipt(
    repo: &git2::Repository,
    origin: String,
    head: git2::Oid,
    tags: &std::collections::BTreeMap<String, git2::Oid>,
) -> Result<()> {
    io::write_json_atomic(
        &repo.path().join("bluink-sync.json"),
        &Receipt {
            origin,
            head: Some(head.to_string()),
            exchanged_at: Some(crate::time::format_seconds(jiff::Timestamp::now())),
            tags: tag_names(tags),
        },
    )
    .map_err(|error| failure(format!("{error:#}")))
}
