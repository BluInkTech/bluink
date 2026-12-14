// SPDX-License-Identifier: MPL-2.0
// Copyright (c) 2023–2026 BluInk

use super::super::{Result, failure};
use super::{Exchange, Remote};
use git2::{Oid, RemoteCallbacks, Repository};
use std::{cell::Cell, collections::BTreeMap};

pub(crate) struct Fetched {
    pub(crate) head: Option<Oid>,
    pub(crate) tags: BTreeMap<String, Oid>,
}

const VERSIONS: &str = "refs/tags/bluink/versions/";

fn callbacks<'a>(remote: &'a Remote, exchange: &'a Exchange) -> RemoteCallbacks<'a> {
    let mut callbacks = RemoteCallbacks::new();
    callbacks.transfer_progress(move |_| exchange.check_cancelled().is_ok());
    callbacks.sideband_progress(move |_| exchange.check_cancelled().is_ok());
    callbacks.push_negotiation(move |updates| {
        exchange
            .check_cancelled()
            .map_err(|_| git2::Error::from_str("Synchronization cancelled"))?;
        for update in updates {
            if update.dst_refname()?.starts_with(VERSIONS)
                && !update.src().is_zero()
                && update.src() != update.dst()
            {
                return Err(git2::Error::from_str(
                    "A named version differs on the destination",
                ));
            }
        }
        Ok(())
    });
    if let Remote::Network(destination) = remote {
        let mut attempted = false;
        callbacks.credentials(move |requested, _, allowed| {
            if attempted
                || url::Url::parse(requested).ok().as_ref() != Some(destination)
                || !allowed.contains(git2::CredentialType::USER_PASS_PLAINTEXT)
            {
                return Err(git2::Error::new(
                    git2::ErrorCode::Auth,
                    git2::ErrorClass::Callback,
                    "Authentication rejected",
                ));
            }
            attempted = true;
            let access = exchange.access.as_ref().ok_or_else(|| {
                git2::Error::new(
                    git2::ErrorCode::Auth,
                    git2::ErrorClass::Callback,
                    "Access token required",
                )
            })?;
            git2::Cred::userpass_plaintext(&access.username, &access.token)
        });
    }
    callbacks
}

fn connection<'a>(repo: &'a Repository, remote: &Remote) -> Result<git2::Remote<'a>> {
    let url = remote.url()?;
    let connection = repo.remote_anonymous(&url)?;
    if connection.url()? != url || connection.pushurl()?.is_some_and(|push| push != url) {
        return Err(failure(
            "A Git URL rewrite changed the configured destination",
        ));
    }
    Ok(connection)
}

fn check_local(remote: &Remote) -> Result<()> {
    if matches!(remote, Remote::Local(_)) {
        remote
            .local_repository()
            .map_err(|error| error.classified("destination_unavailable"))?;
    }
    Ok(())
}

pub(crate) fn fetch(repo: &Repository, remote: &Remote, exchange: &Exchange) -> Result<Fetched> {
    exchange.check_cancelled()?;
    check_local(remote)?;
    let mut connection = connection(repo, remote)?;
    let mut options = git2::FetchOptions::new();
    options
        .remote_callbacks(callbacks(remote, exchange))
        .download_tags(git2::AutotagOption::None)
        .follow_redirects(git2::RemoteRedirect::None);
    connection
        .download(
            &[
                "+refs/heads/main:refs/bluink/incoming/main",
                "+refs/tags/bluink/versions/*:refs/bluink/incoming/tags/*",
            ],
            Some(&mut options),
        )
        .map_err(|error| safe_git_error(&error, exchange))?;
    let mut result = Fetched {
        head: None,
        tags: BTreeMap::new(),
    };
    let mut has_references = false;
    for head in connection
        .list()
        .map_err(|error| safe_git_error(&error, exchange))?
    {
        let name = head.name();
        let oid = head.oid();
        has_references |= name.starts_with("refs/");
        if name == "refs/heads/main" {
            result.head = Some(oid);
        }
        if name.starts_with(VERSIONS) && !name.ends_with("^{}") {
            crate::domain::project::identity::ItemId::try_from(&name[VERSIONS.len()..])?;
            result.tags.insert(name.to_owned(), oid);
        }
    }
    if result.head.is_none() && has_references {
        return Err(failure(
            "Destination contains history without Bluink's main branch; open the existing project instead",
        ));
    }
    if let Some(head) = result.head {
        repo.find_commit(head)?;
    }
    for oid in result.tags.values() {
        repo.find_tag(*oid)?;
    }
    Ok(result)
}

pub(crate) fn keep_incoming(repo: &Repository, result: &Fetched) -> Result<()> {
    if let Some(head) = result.head {
        repo.reference("refs/bluink/incoming/main", head, true, "Bluink fetch")?;
    }
    for (name, oid) in &result.tags {
        repo.reference(
            &format!("refs/bluink/incoming/tags/{}", &name[VERSIONS.len()..]),
            *oid,
            true,
            "Bluink fetch",
        )?;
    }
    Ok(())
}

pub(crate) fn push(
    repo: &Repository,
    remote: &Remote,
    exchange: &Exchange,
    head: Oid,
    tags: &BTreeMap<String, Oid>,
) -> Result<()> {
    exchange.check_cancelled()?;
    check_local(remote)?;
    let mut specs = vec![format!("{head}:refs/heads/main")];
    for (name, id) in tags {
        if !name.starts_with(VERSIONS) {
            return Err(failure("Only Bluink named-version tags can be pushed"));
        }
        specs.push(format!("{id}:{name}"));
    }
    let rejected = Cell::new(false);
    let mut options = git2::PushOptions::new();
    let mut handlers = callbacks(remote, exchange);
    handlers.push_update_reference(|_, status| {
        if status.is_some() {
            rejected.set(true);
        }
        Ok(())
    });
    options
        .remote_callbacks(handlers)
        .follow_redirects(git2::RemoteRedirect::None);
    connection(repo, remote)?
        .push(&specs, Some(&mut options))
        .map_err(|error| safe_git_error(&error, exchange))?;
    if rejected.get() {
        return Err(failure(
            "The destination rejected one or more refs. Check branch and tag permissions.",
        )
        .classified("push_ref_rejected"));
    }
    Ok(())
}

fn safe_git_error(error: &git2::Error, exchange: &Exchange) -> super::super::Error {
    if let Err(cancelled) = exchange.check_cancelled() {
        return cancelled;
    }
    match error.code() {
        git2::ErrorCode::NotFastForward | git2::ErrorCode::Modified => {
            failure("Push rejected by a changed destination. Fetch and retry.")
                .classified("push_rejected")
        }
        git2::ErrorCode::Auth if exchange.access.is_none() => {
            failure("Enter an access token for this repository.")
                .classified("access_token_required")
        }
        git2::ErrorCode::Auth => failure("The destination rejected the access token.")
            .classified("authentication_failed"),
        git2::ErrorCode::Certificate => failure("Could not verify the destination certificate.")
            .classified("certificate_failed"),
        _ => failure(format!(
            "Git exchange failed ({:?}/{:?}). Local changes are preserved.",
            error.class(),
            error.code()
        ))
        .classified("destination_unavailable"),
    }
}
