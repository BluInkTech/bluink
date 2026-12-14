// SPDX-License-Identifier: MPL-2.0
// Copyright (c) 2023–2026 BluInk

//! Embedded Git exchange for HTTPS and directly accessed bare repositories.

mod git;
mod remote;
#[cfg(test)]
mod tests;

pub(crate) use git::{Fetched, fetch, keep_incoming, push};
pub(crate) use remote::Remote;

/// Session credentials are never serialized to Git or project configuration.
pub(crate) struct Access {
    pub(crate) username: String,
    pub(crate) token: String,
}

/// Cancellation and credentials for one exchange with a remote.
#[derive(Clone, Default)]
pub(crate) struct Exchange {
    pub(crate) cancel: Option<std::sync::Arc<std::sync::atomic::AtomicBool>>,
    pub(crate) access: Option<std::sync::Arc<Access>>,
}

impl Exchange {
    pub(crate) fn check_cancelled(&self) -> super::Result<()> {
        if self.cancelled() {
            return Err(cancelled());
        }
        Ok(())
    }

    fn cancelled(&self) -> bool {
        self.cancel
            .as_ref()
            .is_some_and(|cancel| cancel.load(std::sync::atomic::Ordering::Relaxed))
    }
}

fn cancelled() -> super::Error {
    super::failure("Synchronization cancelled; local changes are preserved")
}
