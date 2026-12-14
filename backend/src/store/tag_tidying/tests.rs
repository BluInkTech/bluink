// SPDX-License-Identifier: MPL-2.0
// Copyright (c) 2023–2026 BluInk

use super::*;
use crate::application::catalogue_writes::create_tag;
use crate::domain::project::tag_tidying::MergeReason;
use serde_json::{Value, json};

struct Project {
    store: std::sync::Arc<Store>,
    _root: tempfile::TempDir,
}

fn project() -> Project {
    let root = tempfile::tempdir().unwrap();
    crate::domain::project::facets::initialize(root.path()).unwrap();
    Project {
        store: Store::shared(root.path()).unwrap(),
        _root: root,
    }
}

impl Project {
    fn tag(&self, name: &str) -> String {
        create_tag(&self.store, name).unwrap().id
    }

    fn note(&self, title: &str, text: &str, tags: &[&String]) -> Value {
        super::super::commands::write(
            &self.store,
            json!({"meta":{"type":"page","title":title},"tags":tags,"content":{"document":{"type":"doc","content":[
                {"type":"paragraph","content":[{"type":"text","text":text}]}
            ]}}}),
            None,
            "2026-11-25",
        )
        .unwrap()
    }

    fn read<T>(&self, read: impl FnOnce(&Transaction<'_>) -> Result<T>) -> T {
        self.store.read(read).unwrap()
    }

    fn item(&self, id: &Value) -> Value {
        let id = id.as_str().unwrap().to_owned();
        self.read(|tx| item::read(tx, &id, true)).unwrap()
    }

    fn tags_of(&self, note: &Value) -> Vec<String> {
        let id = note["id"].as_str().unwrap().to_owned();
        self.read(|tx| edges::tags_of(tx, &id))
    }
}

#[test]
fn suggestions_come_from_the_catalogue_and_the_edges() {
    let project = project();
    let novel = project.tag("Novel");
    let novels = project.tag("novels");
    let once = project.tag("Footnote");
    let unused = project.tag("Unused");
    let first = project.note("First", "Text.", &[&novel, &once]);
    project.note("Second", "Text.", &[&novel, &novels]);
    let tidying = project.read(read);
    assert_eq!(tidying.notes, 2);
    assert_eq!(tidying.merges_total, 1);
    let merge = &tidying.merges[0];
    assert_eq!(
        (merge.from.id.as_str(), merge.into.id.as_str(), merge.reason),
        (novels.as_str(), novel.as_str(), MergeReason::Plural)
    );
    assert_eq!(
        (merge.from.count, merge.into.count, merge.together),
        (1, 2, 1)
    );
    // Novels is used once too; Unused is on no note.
    let once_ids: Vec<_> = tidying
        .used_once
        .iter()
        .map(|entry| entry.tag.id.as_str())
        .collect();
    assert_eq!(once_ids, [once.as_str(), novels.as_str()]);
    assert_eq!(tidying.used_once[0].note.id, first["id"].as_str().unwrap());
    assert_eq!(tidying.used_once[0].note.title, "First");
    assert!(!once_ids.contains(&unused.as_str()));
    // Too few notes for any tag to be on nearly everything.
    assert_eq!(tidying.on_nearly_everything, []);
}

#[test]
fn merging_moves_edges_without_repeats_archives_the_tag_and_keeps_revisions() {
    let project = project();
    let from = project.tag("Colour");
    let into = project.tag("Color");
    let other = project.tag("Paint");
    let only_from = project.note("Only from", "Text.", &[&from, &other]);
    let both = project.note("Both", "Text.", &[&from, &into]);
    let only_into = project.note("Only into", "Text.", &[&into]);
    let archived = project.note("Archived", "Text.", &[&from]);
    let archived = super::super::commands::metadata(
        &project.store,
        archived["id"].as_str().unwrap(),
        archived["revision"].as_str(),
        serde_json::Map::from_iter([("state".into(), json!("archived"))]),
        false,
    )
    .unwrap();
    let notes = [&only_from, &both, &only_into, &archived];
    let before: Vec<Value> = notes.iter().map(|note| project.item(&note["id"])).collect();
    let generation: i64 = project
        .read(|tx| Ok(tx.query_row("SELECT generation FROM project_state", [], |row| row.get(0))?));

    let merged = merge(&project.store, &from, &into).unwrap();
    assert_eq!(merged, MergedTags { items: 3, added: 2 });
    let mut expected = vec![into.clone(), other];
    expected.sort();
    assert_eq!(project.tags_of(&only_from), expected);
    assert_eq!(project.tags_of(&both), std::slice::from_ref(&into));
    assert_eq!(project.tags_of(&only_into), std::slice::from_ref(&into));
    assert_eq!(project.tags_of(&archived), std::slice::from_ref(&into));
    // No edge names the merged tag, which is archived.
    let left: i64 = project.read(|tx| {
        Ok(tx.query_row(
            "SELECT count(*) FROM relation r JOIN entity e ON e.id=r.target_id WHERE e.uuid=?1",
            [&from],
            |row| row.get(0),
        )?)
    });
    assert_eq!(left, 0);
    assert_eq!(project.item(&json!(from))["meta"]["state"], "archived");
    // The notes keep their revisions: edges are not part of them.
    for (note, before) in notes.iter().zip(&before) {
        assert_eq!(&project.item(&note["id"]), before);
    }
    // Their edge files are marked for the next checkpoint in the merge.
    let paths: Vec<String> = project.read(|tx| {
        let mut statement = tx.prepare(
            "SELECT path FROM dirty_path WHERE source_kind='relation' AND generation>?1 ORDER BY path",
        )?;
        let rows = statement
            .query_map([generation], |row| row.get(0))?
            .collect::<rusqlite::Result<_>>()?;
        Ok(rows)
    });
    let mut expected: Vec<String> = [&only_from, &both, &archived]
        .iter()
        .map(|note| {
            edge_files::path_for(
                edges::TAG,
                &ItemId::try_from(note["id"].as_str().unwrap()).unwrap(),
            )
        })
        .collect();
    expected.sort();
    expected.dedup();
    assert_eq!(paths, expected);
    // The catalogue counts follow.
    let counts: HashMap<String, usize> = project
        .store
        .list_tags()
        .unwrap()
        .into_iter()
        .map(|entry| (entry.id, entry.usage_count))
        .collect();
    assert_eq!(counts.get(&into), Some(&3));
    assert!(!counts.contains_key(&from));
}

#[test]
fn merging_refuses_the_same_tag_inactive_tags_and_other_items() {
    let project = project();
    let kept = project.tag("Kept");
    let gone = project.tag("Gone");
    let note = project.note("A note", "Text.", &[&kept]);
    super::super::commands::metadata(
        &project.store,
        &gone,
        project.item(&json!(gone))["revision"].as_str(),
        serde_json::Map::from_iter([("state".into(), json!("archived"))]),
        false,
    )
    .unwrap();
    let note_id = note["id"].as_str().unwrap();
    let unknown = uuid::Uuid::now_v7().to_string();
    for (from, into) in [
        (kept.as_str(), kept.as_str()),
        (gone.as_str(), kept.as_str()),
        (kept.as_str(), gone.as_str()),
        (note_id, kept.as_str()),
        (kept.as_str(), note_id),
        (unknown.as_str(), kept.as_str()),
        ("not-an-id", kept.as_str()),
    ] {
        assert!(merge(&project.store, from, into).is_err(), "{from} {into}");
    }
    assert_eq!(project.tags_of(&note), std::slice::from_ref(&kept));
    assert_eq!(project.item(&json!(kept))["meta"]["state"], "active");
}

#[test]
fn suggested_tags_come_from_similar_notes_and_never_repeat_the_notes_own() {
    let project = project();
    let geology = project.tag("Geology");
    let science = project.tag("Science");
    let volcanoes = project.tag("Volcanoes");
    let cooking = project.tag("Cooking");
    let travel = project.tag("Travel");
    project.note(
        "Mount Etna",
        "The volcano erupted lava and magma from its crater near the caldera.",
        &[&geology, &volcanoes],
    );
    project.note(
        "Krakatoa",
        "Magma rose through the caldera before the volcano threw lava and ash.",
        &[&geology, &science],
    );
    project.note(
        "Sourdough",
        "Knead the flour with yeast and water, then bake the bread loaf.",
        &[&cooking],
    );
    project.note(
        "Brioche",
        "Butter, eggs, flour and yeast make a rich bread to bake slowly.",
        &[&cooking],
    );
    project.note(
        "Lisbon",
        "Trams climb the hills above the river towards the castle.",
        &[&travel],
    );
    let note = project.note(
        "Vesuvius",
        "Lava, magma and ash buried the towns below the volcano crater.",
        &[&science],
    );
    let id = note["id"].as_str().unwrap().to_owned();
    let suggested = project.read(|tx| suggest(tx, &id, 5));
    let ids: Vec<_> = suggested.iter().map(|tag| tag.id.as_str()).collect();
    assert_eq!(ids.first(), Some(&geology.as_str()), "{suggested:?}");
    assert!(ids.contains(&volcanoes.as_str()), "{suggested:?}");
    assert!(!ids.contains(&science.as_str()));
    assert!(!ids.contains(&cooking.as_str()));
    assert!(!ids.contains(&travel.as_str()));
    assert_eq!(suggested[0].name, "Geology");
    assert_eq!(suggested[0].notes, 2);
    assert!(
        suggested
            .iter()
            .all(|tag| tag.score > 0.0 && tag.score <= 1.0)
    );
    // The limit bounds them; an archived tag is never offered.
    assert_eq!(project.read(|tx| suggest(tx, &id, 1)).len(), 1);
    merge(&project.store, &volcanoes, &geology).unwrap();
    let after: Vec<_> = project
        .read(|tx| suggest(tx, &id, 5))
        .into_iter()
        .map(|tag| tag.id)
        .collect();
    assert_eq!(after, std::slice::from_ref(&geology));
    // Only notes have suggestions.
    assert!(project.store.read(|tx| suggest(tx, &geology, 5)).is_err());
}

/// The demo's scale in SQLite: 4,500 tags, 50,000 notes with about ten tags
/// each (skewed towards a few), and a body per note in the full-text index.
#[test]
#[ignore = "Large SQLite fixture; run explicitly to measure tag tidying and suggestions."]
fn tidying_and_suggestions_at_the_demos_scale() {
    use crate::store::commands::assemble_item;
    use crate::store::mutations::PreparedChange;
    use std::time::Instant;
    let temporary = tempfile::tempdir().unwrap();
    let store = Store::create(temporary.path(), uuid::Uuid::now_v7()).unwrap();
    let words = |n: usize| {
        (0..40)
            .map(|k| format!("w{}", (n * 7 + k * k * 13) % (200 + k * 50)))
            .collect::<Vec<_>>()
            .join(" ")
    };
    let note = assemble_item(
        &json!({"meta":{"type":"page","title":"Measured"},"content":{"document":{"type":"doc","content":[
            {"type":"paragraph","content":[{"type":"text","text":words(1)}]}
        ]}}}),
        None,
        "UTC",
    )
    .unwrap();
    let id = note["id"].as_str().unwrap().to_owned();
    let prepared = PreparedChange::new(note, None).unwrap();
    let tagged = id.clone();
    store
        .write(move |tx| {
            tx.execute_batch("CREATE TEMP TABLE fixture_id(n INTEGER PRIMARY KEY); WITH RECURSIVE ids(n) AS (VALUES(1) UNION ALL SELECT n+1 FROM ids WHERE n<50000) INSERT INTO fixture_id SELECT n FROM ids;
                INSERT INTO entity(id,uuid) SELECT 1000000+n,printf('01a0e2a0-0000-7000-8000-%012d',n) FROM fixture_id;
                INSERT INTO item(id,header_json,title_sort,created_ms,modified_ms)
                SELECT 1000000+n,json_object('id',printf('01a0e2a0-0000-7000-8000-%012d',n),'revision',printf('01a0e2a0-0000-7000-a000-%012d',n),'meta',json_object('type','page','state','active','title',printf('Page %d',n))),printf('page %d',n),0,0 FROM fixture_id;
                INSERT INTO entity(id,uuid) SELECT 2000000+n,printf('01a0e2a0-0000-7000-9000-%012d',n) FROM fixture_id WHERE n<=4500;
                INSERT INTO item(id,header_json,title_sort,created_ms,modified_ms)
                SELECT 2000000+n,json_object('id',printf('01a0e2a0-0000-7000-9000-%012d',n),'revision',printf('01a0e2a0-0000-7000-b000-%012d',n),'meta',json_object('type','tag','state','active',
                    'title',CASE WHEN n%300=0 THEN printf('Topic %d', n-1) || 's' ELSE printf('topic %d', n) END)),printf('topic %d',n),0,0 FROM fixture_id WHERE n<=4500;
                WITH RECURSIVE k(k) AS (VALUES(0) UNION ALL SELECT k+1 FROM k WHERE k<11)
                INSERT OR IGNORE INTO relation(kind,source_id,target_id)
                SELECT 'tag',1000000+n,2000001+((abs(random())%4500)*(abs(random())%4500))/4500 FROM fixture_id,k;
            ")?;
            let mut insert =
                tx.prepare("INSERT INTO item_fts(rowid,title,body) VALUES(?1,?2,''),(?1+1,'',?3)")?;
            for n in 1..=50_000_usize {
                insert.execute(params![
                    2 * (1_000_000 + i64::try_from(n).unwrap()),
                    normalize::fts_text(&format!("Page {n}")),
                    normalize::fts_text(&words(n))
                ])?;
            }
            drop(insert);
            mutations::apply(tx, &[prepared], &[], None)?;
            edges::put_tags(
                tx,
                &tagged,
                &["01a0e2a0-0000-7000-9000-000000000001"],
            )?;
            tx.execute_batch("ANALYZE")?;
            Ok(())
        })
        .unwrap();
    let edges: i64 = store
        .read(|tx| Ok(tx.query_row("SELECT count(*) FROM relation", [], |row| row.get(0))?))
        .unwrap();
    let mut samples = Vec::new();
    let mut tidying = None;
    for _ in 0..5 {
        let start = Instant::now();
        tidying = Some(store.read(read).unwrap());
        samples.push(start.elapsed());
    }
    samples.sort();
    let tidying = tidying.unwrap();
    assert!(tidying.merges.len() <= tag_tidying::MAX_MERGES);
    assert!(
        tidying
            .merges
            .iter()
            .any(|merge| merge.reason == MergeReason::Plural)
    );
    eprintln!(
        "read_tag_tidying: {edges} edges, {} merges ({} in all), {} used once, {} nearly everywhere, median {:.1} ms",
        tidying.merges.len(),
        tidying.merges_total,
        tidying.used_once_total,
        tidying.on_nearly_everything.len(),
        samples[2].as_secs_f64() * 1000.0
    );
    let mut samples = Vec::new();
    for _ in 0..5 {
        let start = Instant::now();
        let suggested = store.read(|tx| suggest(tx, &id, 5)).unwrap();
        samples.push(start.elapsed());
        assert_ne!(suggested, []);
    }
    samples.sort();
    eprintln!(
        "suggest_tags: median {:.1} ms",
        samples[2].as_secs_f64() * 1000.0
    );
}
