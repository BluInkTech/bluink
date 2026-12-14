// SPDX-License-Identifier: MPL-2.0
// Copyright (c) 2023–2026 BluInk

//! Tidying tags: suggestions worked out from the catalogue and edges, merging
//! two tags, and tags suggested for a note from similar notes.
use serde::Deserialize;

use super::{Application, error::Result};
use crate::domain::project::tag_tidying::TagTidying;
use crate::store::tag_tidying::{self, MergedTags, SuggestedTag};

#[derive(Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[cfg_attr(test, ts(optional_fields = nullable))]
pub(crate) struct MergeTagsRequest {
    /// The tag merged away and archived.
    from: String,
    /// The tag its notes keep.
    into: String,
}

#[derive(Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
#[cfg_attr(test, ts(optional_fields = nullable))]
pub(crate) struct SuggestTagsRequest {
    note_id: String,
    /// At most this many tags, 1 to 20; 5 without one.
    limit: Option<u8>,
}

impl Application {
    pub(crate) fn read_tag_tidying(
        &self,
        _request: super::collections::EmptyRequest,
    ) -> Result<TagTidying> {
        let _operation = self.begin_operation()?;
        self.database()?.read(tag_tidying::read).map_err(Into::into)
    }

    #[expect(
        clippy::needless_pass_by_value,
        reason = "The service consumes its decoded request or owned work at the application boundary."
    )]
    pub(crate) fn merge_tags(&self, request: MergeTagsRequest) -> Result<MergedTags> {
        let _operation = self.begin_operation()?;
        tag_tidying::merge(self.database()?.as_ref(), &request.from, &request.into)
            .map_err(Into::into)
    }

    #[expect(
        clippy::needless_pass_by_value,
        reason = "The service consumes its decoded request or owned work at the application boundary."
    )]
    pub(crate) fn suggest_tags(&self, request: SuggestTagsRequest) -> Result<Vec<SuggestedTag>> {
        let _operation = self.begin_operation()?;
        let limit = usize::from(request.limit.unwrap_or(5).clamp(1, 20));
        self.database()?
            .read(|tx| tag_tidying::suggest(tx, &request.note_id, limit))
            .map_err(Into::into)
    }
}
