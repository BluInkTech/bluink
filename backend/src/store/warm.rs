// SPDX-License-Identifier: MPL-2.0
// Copyright (c) 2023–2026 BluInk

//! A server's first page asks for the tag and label catalogues and walks the
//! item indexes at once, just when the project file is least likely to be in
//! the system's cache. Warming them while the browser loads lets those first
//! requests read memory rather than wait on the disk one page at a time.
//!
//! After them come the parts the first folders and tags opened read: the item
//! headers a list shows and the links counting a tag's neighbours walks. On
//! a large project these are tens of megabytes read in order in the
//! background, where each first request would otherwise read them scattered,
//! one page at a time, after a restart has emptied the system's cache.

use super::{Result, Store};

/// Each scan reads one index whole, a few megabytes, and none reads an item row.
const INDEX_SCANS: [&str; 4] = [
    "SELECT max(created_ms),max(modified_ms) FROM item INDEXED BY item_query_header",
    "SELECT count(title_sort) FROM item INDEXED BY item_by_title",
    "SELECT count(modified_ms) FROM item INDEXED BY item_by_modified",
    "SELECT count(uuid) FROM entity INDEXED BY sqlite_autoindex_entity_1",
];

/// Each reads one table or index whole, with the plan that says so: the
/// entity rows a count names its tags by, both orders of the links, and the
/// item headers. They follow the index scans, as the first page needs those.
const TABLE_SCANS: [(&str, &str); 4] = [
    (
        "SELECT count(bucket) FROM entity NOT INDEXED",
        "SCAN entity",
    ),
    (
        "SELECT count(target_id) FROM relation INDEXED BY relation_reverse",
        "COVERING INDEX relation_reverse",
    ),
    ("SELECT count(*) FROM relation", "SCAN relation"),
    // The headers' text, which a list shows, is read in full.
    (
        "SELECT sum(length(header_json)) FROM item NOT INDEXED",
        "SCAN item",
    ),
];

impl Store {
    /// Best-effort: a failure leaves the project as cold as it was. The
    /// catalogues go first, as the first requests wait on them; the scans use
    /// their own connection, so they never hold a request's reader.
    pub(crate) fn warm(&self) -> Result<()> {
        self.list_tags()?;
        self.list_facets()?;
        self.read_snapshot(|tx| {
            for scan in INDEX_SCANS {
                tx.query_row(scan, [], |_| Ok(()))?;
            }
            Ok(())
        })?;
        // Each in its own snapshot, so none holds back the write-ahead log
        // for the seconds a cold disk can take to read them all.
        for (scan, _) in TABLE_SCANS {
            self.read_snapshot(|tx| Ok(tx.query_row(scan, [], |_| Ok(()))?))?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn warming_fills_the_catalogues_and_scans_every_named_index() {
        let root = tempfile::tempdir().unwrap();
        let store = Store::create(root.path(), uuid::Uuid::now_v7()).unwrap();
        store.warm().unwrap();
        assert!(store.facet_cache.tags.lock().unwrap().is_some());
        assert!(store.facet_cache.labels.lock().unwrap().is_some());
        // An index renamed or dropped would make its scan fail, not go quiet.
        store
            .read(|tx| {
                for scan in INDEX_SCANS {
                    let plan: String =
                        tx.query_row(&format!("EXPLAIN QUERY PLAN {scan}"), [], |row| row.get(3))?;
                    assert!(plan.contains("COVERING INDEX"), "{scan}: {plan}");
                }
                for (scan, expected) in TABLE_SCANS {
                    let plan: String =
                        tx.query_row(&format!("EXPLAIN QUERY PLAN {scan}"), [], |row| row.get(3))?;
                    assert!(plan.contains(expected), "{scan}: {plan}");
                }
                Ok(())
            })
            .unwrap();
    }
}
