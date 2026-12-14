// SPDX-License-Identifier: MPL-2.0
use crate::catalogue::{FacetEntry, MetadataField, TagEntry};
use crate::store::{Result, Store, error, fields, query};
use rusqlite::Transaction;
use std::sync::{Arc, Mutex};

pub(crate) fn metadata_fields(tx: &Transaction<'_>) -> Result<Vec<MetadataField>> {
    Ok(fields::schema(tx)?.metadata().to_vec())
}

#[derive(Default)]
pub(in crate::store) struct FacetCache {
    pub(in crate::store) labels: Mutex<Option<Snapshot<FacetEntry>>>,
    pub(in crate::store) tags: Mutex<Option<Snapshot<TagEntry>>>,
}

pub(in crate::store) struct Snapshot<T> {
    version: (String, i64),
    rows: Arc<[T]>,
}

/// One reader computes a missing catalogue per kind. Requests for both
/// kinds can reuse those same results from their own read snapshot.
fn cached<T>(
    slot: &Mutex<Option<Snapshot<T>>>,
    version: &(String, i64),
    compute: impl FnOnce() -> Result<Vec<T>>,
) -> Result<Arc<[T]>> {
    let mut cached = slot.lock().map_err(error::poisoned)?;
    if let Some(entry) = cached.as_ref().filter(|entry| entry.version == *version) {
        return Ok(Arc::clone(&entry.rows));
    }
    let rows: Arc<[T]> = Arc::from(compute()?);
    // An older reader still answers its own snapshot without evicting a
    // catalogue already computed for a newer generation in the same epoch.
    if !cached
        .as_ref()
        .is_some_and(|entry| entry.version.0 == version.0 && entry.version.1 > version.1)
    {
        *cached = Some(Snapshot {
            version: version.clone(),
            rows: Arc::clone(&rows),
        });
    }
    drop(cached);
    Ok(rows)
}

fn version(tx: &Transaction<'_>) -> Result<(String, i64)> {
    Ok(tx.query_row(
        "SELECT change_epoch,generation FROM project_state WHERE singleton=1",
        [],
        |r| Ok((r.get(0)?, r.get(1)?)),
    )?)
}

impl Store {
    /// Labels used by active pages or declared.
    pub(crate) fn list_facets(&self) -> Result<Vec<FacetEntry>> {
        self.read(|tx| self.label_snapshot(tx))
    }

    fn label_snapshot(&self, tx: &Transaction<'_>) -> Result<Vec<FacetEntry>> {
        let rows = cached(&self.facet_cache.labels, &version(tx)?, || {
            query::label_catalogue(tx)
        })?;
        Ok(rows.to_vec())
    }

    /// Active tags and the tags active pages use without a record.
    pub(crate) fn list_tags(&self) -> Result<Vec<TagEntry>> {
        self.read(|tx| self.tag_snapshot(tx))
    }

    fn tag_snapshot(&self, tx: &Transaction<'_>) -> Result<Vec<TagEntry>> {
        let rows = cached(&self.facet_cache.tags, &version(tx)?, || {
            query::tag_catalogue(tx)
        })?;
        Ok(rows.to_vec())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::store::commands::assemble_item;
    use crate::store::{
        changes, item,
        mutations::{self, PreparedChange},
    };
    use serde_json::json;
    use uuid::Uuid;

    #[test]
    fn catalogue_cache_follows_database_snapshots_across_process_connections() {
        let root = tempfile::tempdir().unwrap();
        let reader = Store::create(root.path(), Uuid::now_v7()).unwrap();
        // Separate pools and writer threads have no shared in-memory notifications.
        let writer = Store::open(root.path()).unwrap();
        let tag = assemble_item(
            &json!({"meta":{"type":"tag"},"content":{"name":"History"}}),
            None,
            "UTC",
        )
        .unwrap();
        let tag_id = tag["id"].as_str().unwrap().to_owned();
        let value=assemble_item(&json!({"meta":{"type":"page","title":"Source"},"content":{"document":{"type":"doc","content":[{"type":"paragraph","attrs":{"id":"p","labels":["quote"]}}]}}}),None,"UTC").unwrap();
        let id = value["id"].as_str().unwrap().to_owned();
        let create = [
            PreparedChange::new(tag, None).unwrap(),
            PreparedChange::new(value, None).unwrap(),
        ];
        assert_eq!(reader.list_tags().unwrap().len(), 0);
        reader
            .read(|old| {
                assert_eq!(reader.tag_snapshot(old)?.len(), 0);
                let tagged = (id.clone(), tag_id.clone());
                writer.write(move |tx| {
                    mutations::apply(tx, &create, &[], None)?;
                    crate::store::edges::put_tags(tx, &tagged.0, &[&tagged.1])
                })?;
                let tags = reader.list_tags()?;
                assert_eq!(tags[0].usage_count, 1);
                assert_eq!(tags[0].name.as_deref(), Some("History"));
                assert!(!tags[0].inferred);
                assert_eq!(reader.tag_snapshot(old)?.len(), 0);
                Ok(())
            })
            .unwrap();
        let cached = || {
            Arc::clone(
                &reader
                    .facet_cache
                    .tags
                    .lock()
                    .unwrap()
                    .as_ref()
                    .unwrap()
                    .rows,
            )
        };
        let before = cached();
        assert_eq!(reader.list_tags().unwrap().len(), 1);
        assert!(Arc::ptr_eq(&before, &cached()));
        assert_eq!(reader.list_facets().unwrap()[0].key, "quote");
        writer.write(|_| Ok(())).unwrap();
        assert_eq!(reader.list_tags().unwrap()[0].id, tag_id);
        assert!(Arc::ptr_eq(&before, &cached()));
        writer
            .write(move |tx| {
                let header = item::read_header(tx, &id)?.unwrap();
                mutations::metadata(
                    tx,
                    &id,
                    header.value["revision"].as_str().unwrap(),
                    json!({"state":"archived"}).as_object().unwrap(),
                )?;
                Ok(())
            })
            .unwrap();
        // The declared tag stays listed when no active page uses it.
        assert_eq!(reader.list_tags().unwrap()[0].usage_count, 0);
        let archived = cached();
        writer.write(changes::reset_after_rebuild).unwrap();
        assert_eq!(reader.list_tags().unwrap().len(), 1);
        assert!(!Arc::ptr_eq(&archived, &cached()));
        let same_generation = cached();
        writer
            .write(|tx| {
                tx.execute(
                    "UPDATE project_state SET change_epoch=?1",
                    [Uuid::now_v7().to_string()],
                )?;
                Ok(())
            })
            .unwrap();
        assert_eq!(reader.list_tags().unwrap().len(), 1);
        assert!(!Arc::ptr_eq(&same_generation, &cached()));
    }
}
