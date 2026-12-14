// SPDX-License-Identifier: MPL-2.0
use super::*;
use crate::store::{Store, maintenance};
use uuid::Uuid;

const NEXT: i64 = SCHEMA_VERSION + 1;
const LATEST: i64 = NEXT + 1;

fn first(tx: &Transaction<'_>) -> Result<()> {
    tx.execute_batch(
        "CREATE TABLE migrated_one(value TEXT); INSERT INTO migrated_one VALUES ('preserved');",
    )?;
    Ok(())
}
fn second(tx: &Transaction<'_>) -> Result<()> {
    tx.execute_batch("ALTER TABLE migrated_one ADD COLUMN ordering INTEGER;")?;
    Ok(())
}
fn fail(tx: &Transaction<'_>) -> Result<()> {
    tx.execute_batch("INSERT INTO missing_table VALUES (1)")?;
    Ok(())
}
fn fixture() -> (tempfile::TempDir, Store, tempfile::TempDir) {
    let root = tempfile::tempdir().unwrap();
    let store = Store::create(root.path(), Uuid::now_v7()).unwrap();
    checkpoints::initialize(root.path()).unwrap();
    private_state(&store);
    let output = tempfile::tempdir().unwrap();
    (root, store, output)
}

#[test]
fn startup_validates_the_registry_before_writes_and_resumes_a_verified_snapshot() {
    let (root, old_store, output) = fixture();
    let path = old_store.path().to_owned();
    let missing = [Step {
        from: NEXT,
        to: LATEST,
        apply: second,
    }];
    assert!(upgrade(root.path(), &path, LATEST, &missing).is_err());
    assert!(!root.path().join(".backups").exists());
    let steps = [
        Step {
            from: SCHEMA_VERSION,
            to: NEXT,
            apply: first,
        },
        Step {
            from: NEXT,
            to: LATEST,
            apply: second,
        },
    ];
    let snapshot = output.path().join("protected.sqlite3");
    prepare(root.path(), &snapshot, &steps, LATEST).unwrap();
    upgrade(root.path(), &path, LATEST, &steps).unwrap();
    assert!(!root.path().join(".backups").exists());
    let db = Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_ONLY).unwrap();
    assert_eq!(
        db.pragma_query_value(None, "user_version", |row| row.get::<_, i64>(0))
            .unwrap(),
        LATEST
    );
    assert_private_state(&db);
    // A writer opened by the previous binary must reject the upgraded schema.
    assert!(
        old_store
            .write(|tx| {
                tx.execute("DELETE FROM activity_pending", [])?;
                Ok(())
            })
            .is_err()
    );
    assert_private_state(&db);
}

fn private_state(store: &Store) {
    use crate::store::{
        item::{ExpectedRevision, PreparedItem},
        receipts::{self, Submission},
    };
    use serde_json::json;
    let first=crate::store::commands::assemble_item(&json!({"meta":{"type":"page","title":"Retained base"},"content":{"document":{"type":"doc","content":[{"type":"paragraph","attrs":{"id":"a"}}]}}}),None,"UTC").unwrap();
    let next = crate::store::commands::assemble_item(
        &json!({"id":first["id"],"meta":{"type":"page","title":"Uncheckpointed save"}}),
        Some(&first),
        "UTC",
    )
    .unwrap();
    let before = PreparedItem::new(&first).unwrap();
    let after = PreparedItem::new(&next).unwrap();
    store
        .write(move |tx| {
            let id = before.install(tx, ExpectedRevision::New)?;
            let base = first["revision"].as_str().unwrap();
            let accepted = next["revision"].as_str().unwrap();
            after.install(tx, ExpectedRevision::Exact(base))?;
            receipts::complete(
                tx,
                &Submission {
                    item: id,
                    device: "offline",
                    id: "pending-ack",
                    hash: "identity",
                    base,
                },
                accepted,
                &json!({"accepted":accepted}),
            )?;
            tx.execute(
                "INSERT INTO activity_pending VALUES ('2026-11-01',?1,3,0,1,0)",
                [id],
            )?;
            Ok(())
        })
        .unwrap();
}

fn assert_private_state(connection: &Connection) {
    for table in ["item", "item_body", "submission", "activity_pending"] {
        assert_eq!(
            connection
                .query_row::<i64, _, _>(&format!("SELECT count(*) FROM {table}"), [], |row| row
                    .get(0))
                .unwrap(),
            1
        );
    }
    let title: String = connection
        .query_row(
            "SELECT json_extract(header_json,'$.meta.title') FROM item",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(title, "Uncheckpointed save");
}

#[test]
fn ordered_upgrade_commits_all_steps_and_preserves_other_pins() {
    let (root, store, output) = fixture();
    let other = maintenance::protect(&store, "backup", &output.path().join("other")).unwrap();
    let prepared = prepare(
        root.path(),
        &output.path().join("before.sqlite3"),
        &[],
        SCHEMA_VERSION,
    )
    .unwrap();
    let steps = [
        Step {
            from: SCHEMA_VERSION,
            to: NEXT,
            apply: first,
        },
        Step {
            from: NEXT,
            to: LATEST,
            apply: second,
        },
    ];
    drop(store);
    apply(root.path(), &prepared, &steps, LATEST).unwrap();
    let connection = Connection::open(root.path().join(super::super::DATABASE_NAME)).unwrap();
    assert_eq!(
        connection
            .pragma_query_value::<i64, _>(None, "user_version", |row| row.get(0))
            .unwrap(),
        LATEST
    );
    assert_eq!(
        connection
            .query_row::<String, _, _>("SELECT value FROM migrated_one", [], |row| row.get(0))
            .unwrap(),
        "preserved"
    );
    assert!(
        connection
            .query_row::<bool, _, _>(
                "SELECT EXISTS(SELECT 1 FROM maintenance_pin WHERE id=?1)",
                [&other.id],
                |row| row.get(0)
            )
            .unwrap()
    );
    assert!(
        !connection
            .query_row::<bool, _, _>(
                "SELECT EXISTS(SELECT 1 FROM maintenance_pin WHERE id=?1)",
                [prepared.snapshot.maintenance_pin],
                |row| row.get(0)
            )
            .unwrap()
    );
    assert_private_state(&connection);
    drop(connection);
    let before = std::fs::read(root.path().join(super::super::DATABASE_NAME)).unwrap();
    assert!(Store::open(root.path()).is_err());
    assert_eq!(
        std::fs::read(root.path().join(super::super::DATABASE_NAME)).unwrap(),
        before
    );
}

#[test]
fn failed_second_step_rolls_back_schema_and_keeps_snapshot_and_cleanup_protection() {
    let (root, store, output) = fixture();
    let prepared = prepare(
        root.path(),
        &output.path().join("before.sqlite3"),
        &[],
        SCHEMA_VERSION,
    )
    .unwrap();
    drop(store);
    let steps = [
        Step {
            from: SCHEMA_VERSION,
            to: NEXT,
            apply: first,
        },
        Step {
            from: NEXT,
            to: LATEST,
            apply: fail,
        },
    ];
    assert!(apply(root.path(), &prepared, &steps, LATEST).is_err());
    let store = Store::open(root.path()).unwrap();
    store
        .read(|tx| {
            assert_eq!(
                tx.pragma_query_value::<i64, _>(None, "user_version", |row| row.get(0))?,
                SCHEMA_VERSION
            );
            assert!(!tx.query_row::<bool, _, _>(
                "SELECT EXISTS(SELECT 1 FROM sqlite_schema WHERE name='migrated_one')",
                [],
                |row| row.get(0)
            )?);
            assert!(maintenance::protected(tx)?);
            assert_private_state(tx);
            Ok(())
        })
        .unwrap();
    let pruned = maintenance::prune(&store, i64::MAX).unwrap();
    assert_eq!((pruned.receipts, pruned.revision_hashes), (0, 0));
    assert!(prepared.path.exists());
}

#[test]
fn migration_rejects_missing_reverse_and_out_of_order_steps_before_applying() {
    for steps in [
        vec![Step {
            from: 2,
            to: 3,
            apply: first,
        }],
        vec![Step {
            from: 1,
            to: 3,
            apply: first,
        }],
        vec![Step {
            from: 1,
            to: 0,
            apply: first,
        }],
    ] {
        assert!(validate_steps(1, 3, &steps).is_err());
    }
    assert!(validate_steps(2, 1, &[]).is_err());
    assert!(validate_steps(0, 0, &[]).is_err());
    assert!(validate_steps(1, 2, &[]).is_err());
}

#[test]
fn a_save_after_snapshot_refuses_upgrade_without_changing_schema() {
    let (root, store, output) = fixture();
    let prepared = prepare(
        root.path(),
        &output.path().join("before.sqlite3"),
        &[],
        SCHEMA_VERSION,
    )
    .unwrap();
    store
        .write(|tx| {
            tx.execute("UPDATE project_state SET generation=generation+1", [])?;
            Ok(())
        })
        .unwrap();
    let steps = [Step {
        from: SCHEMA_VERSION,
        to: NEXT,
        apply: first,
    }];
    drop(store);
    assert!(
        apply(root.path(), &prepared, &steps, NEXT)
            .unwrap_err()
            .to_string()
            .contains("changed")
    );
    assert!(
        Store::open(root.path())
            .unwrap()
            .read(maintenance::protected)
            .unwrap()
    );
}

#[test]
fn schema_one_projects_existing_facets_without_changing_saved_items() {
    let (root, store, output) = fixture();
    store
        .write(|tx| {
            tx.execute_batch(
                "INSERT INTO entity(uuid) VALUES ('facet-id');
             INSERT INTO relation(kind,source_id,target_id)
             SELECT 'tag',i.id,e.id FROM item i CROSS JOIN entity e WHERE e.uuid='facet-id';
             DROP TRIGGER page_facet_relation_added;
             DROP TRIGGER page_facet_relation_removed;
             DROP TRIGGER page_facet_owner_added;
             DROP TRIGGER page_facet_owner_removed;
             DROP TRIGGER page_facet_owner_changed;
             DROP TABLE page_facet_count;
             DROP INDEX item_tag_names;
             PRAGMA user_version=1;",
            )?;
            Ok(())
        })
        .unwrap();
    let pending = output.path().join("restore.sqlite3");
    let prepared = prepare(root.path(), &pending, STEPS, SCHEMA_VERSION).unwrap();
    let restored = output.path().join("restored.sqlite3");
    std::fs::copy(&pending, &restored).unwrap();
    let mut copy = Connection::open(&restored).unwrap();
    let tx = copy.transaction().unwrap();
    let verified = snapshot::verify_schema(&tx, &prepared.snapshot.maintenance_pin, 1).unwrap();
    assert_eq!(verified, prepared.snapshot);
    snapshot::prepare_restore(&tx, &verified, restore_steps(1).unwrap()).unwrap();
    tx.commit().unwrap();
    assert_eq!(
        copy.query_row("SELECT usage_count FROM page_facet_count", [], |r| r
            .get::<_, i64>(0))
            .unwrap(),
        1,
    );
    assert_private_state(&copy);
    drop(store);
    let upgraded = Store::open(root.path()).unwrap();
    let tags = upgraded.list_tags().unwrap();
    assert_eq!(tags.len(), 1);
    assert_eq!(tags[0].id, "facet-id");
    assert!(tags[0].inferred);
    assert_eq!(tags[0].usage_count, 1);
    let db = Connection::open(upgraded.path()).unwrap();
    assert_private_state(&db);
}

#[test]
fn schema_two_gains_the_tag_name_index_and_lists_tags_from_it() {
    let (root, store, _output) = fixture();
    let tag = crate::store::commands::assemble_item(
        &serde_json::json!({"meta":{"type":"tag"},"content":{"name":"History"}}),
        None,
        "UTC",
    )
    .unwrap();
    let create = [crate::store::mutations::PreparedChange::new(tag, None).unwrap()];
    store
        .write(move |tx| crate::store::mutations::apply(tx, &create, &[], None))
        .unwrap();
    store
        .write(|tx| {
            tx.execute_batch("DROP INDEX item_tag_names; PRAGMA user_version=2;")?;
            Ok(())
        })
        .unwrap();
    drop(store);
    let upgraded = Store::open(root.path()).unwrap();
    let tags = upgraded.list_tags().unwrap();
    assert_eq!(tags.len(), 1);
    assert_eq!(tags[0].name.as_deref(), Some("History"));
    assert!(!tags[0].inferred);
    let db = Connection::open(upgraded.path()).unwrap();
    assert_eq!(
        db.pragma_query_value(None, "user_version", |row| row.get::<_, i64>(0))
            .unwrap(),
        3
    );
    // The step adds the index exactly as a new project's schema declares it.
    let declared: String = db
        .query_row(
            "SELECT sql FROM sqlite_schema WHERE type='index' AND name='item_tag_names'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert!(
        declared.contains("WHERE type = 'tag' AND state = 'active'"),
        "{declared}"
    );
    // The version-2 database stays behind as the upgrade's verified backup.
    assert!(
        std::fs::read_dir(root.path().join(".backups"))
            .unwrap()
            .any(|entry| entry
                .unwrap()
                .file_name()
                .to_string_lossy()
                .starts_with("schema-2-to-3-"))
    );
}

/// The project root a step reads its reported progress for.
static OBSERVED_ROOT: std::sync::Mutex<Option<PathBuf>> = std::sync::Mutex::new(None);
/// What the upgrade reported while the step ran.
static OBSERVED_STEP: std::sync::Mutex<Option<&'static str>> = std::sync::Mutex::new(None);

fn observe(tx: &Transaction<'_>) -> Result<()> {
    let root = OBSERVED_ROOT.lock().unwrap().clone().unwrap();
    *OBSERVED_STEP.lock().unwrap() = progress(&root);
    first(tx)
}

#[test]
fn an_upgrade_reports_its_step_while_it_runs_and_clears_it_after() {
    let (root, store, _output) = fixture();
    let path = store.path().to_owned();
    *OBSERVED_ROOT.lock().unwrap() = Some(root.path().to_owned());
    let steps = [Step {
        from: SCHEMA_VERSION,
        to: NEXT,
        apply: observe,
    }];
    assert_eq!(progress(root.path()), None);
    upgrade(root.path(), &path, NEXT, &steps).unwrap();
    assert_eq!(*OBSERVED_STEP.lock().unwrap(), Some(UPGRADING));
    assert_eq!(progress(root.path()), None);
}
