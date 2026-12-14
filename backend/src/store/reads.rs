// SPDX-License-Identifier: MPL-2.0
//! Application reads share one SQLite snapshot for selection and hydration.
pub(crate) mod analytics;
pub(crate) mod calendar;
pub(crate) mod capabilities;
pub(crate) mod catalogue;
pub(crate) mod collections;
pub(crate) mod connections;
pub(crate) mod decisions;
pub(crate) mod document_graph;
pub(crate) mod items;
pub(crate) mod map;
pub(crate) mod snippets;

pub(crate) fn timezone(tx: &rusqlite::Transaction<'_>) -> super::Result<jiff::tz::TimeZone> {
    let config = super::project::read_config(tx)?;
    let timezone = config["analytics"]["timezone"]
        .as_str()
        .ok_or_else(|| super::Error::Invalid("Project timezone is missing.".into()))?;
    crate::time::project_timezone(timezone).map_err(super::Error::Invalid)
}

#[cfg(test)]
mod tests;
