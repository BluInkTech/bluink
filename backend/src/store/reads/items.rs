// SPDX-License-Identifier: MPL-2.0
use crate::store::{Error, Result, query};
use crate::{
    domain::project::query::QueryDocument,
    records::items::{PublicItem, QueryItemsRequest, QueryItemsResult, ReadItemsRequest},
};
use rusqlite::Transaction;

pub(crate) fn read_item(tx: &Transaction<'_>, id: &str, content: bool) -> Result<PublicItem> {
    read_optional(tx, id, content)?.ok_or_else(|| Error::Invalid(format!("Item {id} not found")))
}

fn read_optional(tx: &Transaction<'_>, id: &str, content: bool) -> Result<Option<PublicItem>> {
    if !crate::domain::project::identity::is_item_id(id) {
        return Err(Error::Invalid(format!("Invalid Bluink item id: {id}")));
    }
    crate::store::edges::read_with_tags(tx, id, content)?
        .map(|value| crate::records::items::canonical_item(value, content))
        .transpose()
}

pub(crate) fn read_items(
    tx: &Transaction<'_>,
    request: &ReadItemsRequest,
) -> Result<Vec<PublicItem>> {
    if request.ids.len() > 512 {
        return Err(Error::Invalid("Read up to 512 item IDs.".into()));
    }
    request
        .ids
        .iter()
        .map(|id| read_optional(tx, id, request.options.content == Some(true)))
        .filter_map(std::result::Result::transpose)
        .collect()
}

pub(crate) fn query_items(
    tx: &Transaction<'_>,
    request: &QueryItemsRequest,
    timezone: jiff::tz::TimeZone,
) -> Result<QueryItemsResult> {
    let limit = request.limit.unwrap_or(1000);
    if !(1..=10_000).contains(&limit) {
        return Err(Error::Invalid(
            "Choose an item page size from 1 to 10000.".into(),
        ));
    }
    query::search(
        tx,
        &request.query,
        &query::SearchOptions {
            content: request.options.content == Some(true),
            limit,
            offset: request.offset.unwrap_or(0),
            timezone,
        },
    )
}

/// The active pages among `ids` that match `document`, in candidate order.
pub(crate) fn resolve_notes(
    tx: &Transaction<'_>,
    document: &QueryDocument,
    ids: &[String],
    limit: u8,
    timezone: jiff::tz::TimeZone,
) -> Result<Vec<PublicItem>> {
    if ids.len() > 50 || !(1..=50).contains(&limit) {
        return Err(Error::Invalid(
            "Resolve up to 50 note candidates and choose a limit from 1 to 50.".into(),
        ));
    }
    if ids
        .iter()
        .any(|id| !crate::domain::project::identity::is_item_id(id))
    {
        return Err(Error::Invalid(
            "Note candidates need valid Bluink note IDs.".into(),
        ));
    }
    query::candidate_page_cards(tx, document, ids, limit, timezone)
}
