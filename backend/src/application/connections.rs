// SPDX-License-Identifier: MPL-2.0
// Copyright (c) 2023–2026 BluInk

//! A note's connections, for the panel under its page: its neighbours either
//! way, the links among them and the notes to suggest linking.
use serde::Deserialize;

use super::{Application, error::Result};
use crate::domain::project::connections::NoteConnections;

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub(crate) struct ReadNoteConnectionsRequest {
    note_id: String,
}

impl Application {
    #[expect(
        clippy::needless_pass_by_value,
        reason = "The service consumes its decoded request or owned work at the application boundary."
    )]
    pub(crate) fn read_note_connections(
        &self,
        request: ReadNoteConnectionsRequest,
    ) -> Result<NoteConnections> {
        let _operation = self.begin_operation()?;
        self.database()?
            .read(|tx| crate::store::reads::connections::read(tx, &request.note_id))
            .map_err(Into::into)
    }
}
