// SPDX-License-Identifier: MPL-2.0
// Copyright (c) 2023–2026 BluInk

//! The map view's read: Rust groups, ranks and links the notes; the browser
//! lays them out and draws them.
use super::{
    Application,
    error::{Result, invalid_request},
};
use crate::domain::project::map::{MapEdges, MapGroupBy, MapMode, MapResult, NOTE_LIMIT};
use crate::structured_query::document::QueryDocument;
use serde::Deserialize;

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[cfg_attr(test, ts(optional_fields = nullable))]
pub(crate) struct ReadMapRequest {
    /// The notes mapped, as every scoped read takes them: the folder's notes
    /// query with the view's and the location's conditions. Every active
    /// note without one.
    query: Option<QueryDocument>,
    /// The search: notes it does not hold are sent with `matches: false`.
    search: Option<QueryDocument>,
    group_by: MapGroupBy,
    /// Page links when absent.
    edges: Option<MapEdges>,
    mode: MapMode,
    /// The most notes sent, from 1 to 5,000 (the default).
    limit: Option<u32>,
}

impl Application {
    pub(crate) fn read_map(&self, request: ReadMapRequest) -> Result<MapResult> {
        let _operation = self.begin_operation()?;
        request.group_by.validate().map_err(invalid_request)?;
        let limit = request.limit.map_or(NOTE_LIMIT, |limit| limit as usize);
        if !(1..=NOTE_LIMIT).contains(&limit) {
            return Err(invalid_request(format!(
                "Choose a limit from 1 to {NOTE_LIMIT} notes."
            )));
        }
        let scope = request.query.unwrap_or_default();
        self.database()?
            .read(|tx| {
                crate::store::reads::map::read(
                    tx,
                    &crate::store::reads::map::MapRead {
                        scope: &scope,
                        search: request.search.as_ref(),
                        group_by: &request.group_by,
                        edges: request.edges.unwrap_or_default(),
                        mode: request.mode,
                        limit,
                        timezone: crate::store::reads::timezone(tx)?,
                    },
                )
            })
            .map_err(Into::into)
    }
}
