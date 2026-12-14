// SPDX-License-Identifier: MPL-2.0
// Copyright (c) 2023–2026 BluInk
use crate::versioning::{History, Result, transport};
use std::sync::{Arc, atomic::AtomicBool};

impl History {
    pub(crate) fn cancel_sync(&self) {
        let worker = self
            .worker
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if worker.owners <= 1 {
            self.sync_cancel
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .store(true, std::sync::atomic::Ordering::Release);
        }
    }

    #[cfg(test)]
    pub(in crate::versioning) fn exchange(&self) -> Result<transport::Exchange> {
        self.exchange_for("", None)
    }

    pub(super) fn exchange_for(
        &self,
        origin: &str,
        input: Option<&super::model::AccessInput>,
    ) -> Result<transport::Exchange> {
        use crate::versioning::failure;
        let access = if let Some(input) = input {
            if !matches!(
                transport::Remote::parse(origin)?,
                transport::Remote::Network(_)
            ) {
                return Err(failure("Access tokens require an HTTPS repository"));
            }
            if !input.private_repository {
                return Err(failure(
                    "Confirm this repository is private before connecting",
                ));
            }
            if input.username.trim().is_empty()
                || input.token.trim().is_empty()
                || input.username.contains(':')
                || input.username.chars().any(char::is_control)
                || input.token.chars().any(char::is_control)
            {
                return Err(failure("Enter a username and access token"));
            }
            Some(Arc::new(transport::Access {
                username: input.username.clone(),
                token: input.token.clone(),
            }))
        } else {
            self.access
                .lock()
                .map_err(|_| failure("Access token lock was poisoned"))?
                .as_ref()
                .filter(|(destination, _)| destination == origin)
                .map(|(_, access)| Arc::clone(access))
        };
        let exchange = transport::Exchange {
            cancel: Some(self.cancellation()?),
            access,
        };
        exchange.check_cancelled()?;
        Ok(exchange)
    }

    pub(in crate::versioning) fn cancellation(&self) -> Result<Arc<AtomicBool>> {
        let token = self.sync_cancel.lock().map_err(|_| {
            crate::versioning::failure("Synchronization cancellation lock was poisoned")
        })?;
        Ok(Arc::clone(&token))
    }
}
