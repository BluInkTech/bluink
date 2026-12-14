// SPDX-License-Identifier: MPL-2.0
// Copyright (c) 2023–2026 BluInk

//! Durable transaction notifications, independent of browser or process lifetime.

use crate::store::changes::{ChangeCursor, ReadChangesRequest, ReadChangesResult};
impl super::Application {
    /// Wake-ups for a browser's change feed. They carry only the newest head;
    /// the browser still reads every change through `read_changes`.
    pub(crate) fn subscribe_changes(
        &self,
    ) -> super::error::Result<tokio::sync::watch::Receiver<ChangeCursor>> {
        let _operation = self.begin_operation()?;
        Ok(self.database()?.subscribe_changes())
    }

    pub(crate) fn read_changes(
        &self,
        request: ReadChangesRequest,
    ) -> super::error::Result<ReadChangesResult> {
        let _operation = self.begin_operation()?;
        let cursor = request.cursor;
        self.database()?
            .read_changes(cursor.as_ref())
            .map_err(Into::into)
    }
}
