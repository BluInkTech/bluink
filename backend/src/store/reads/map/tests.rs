// SPDX-License-Identifier: MPL-2.0
// Copyright (c) 2023–2026 BluInk

use super::*;
use crate::application::catalogue_writes::create_tag;
use crate::domain::project::folders::Placement;
use crate::domain::project::map::{MapGroupRole, MapNote};
use crate::domain::project::query::{Comparison, Condition, Polarity, Predicate};
use crate::store::{Store, commands};
use serde_json::{Value as Json, json};

const DAY: &str = "2026-11-26";

struct Project {
    store: std::sync::Arc<Store>,
    _root: tempfile::TempDir,
}

fn project() -> Project {
    let root = tempfile::tempdir().unwrap();
    crate::domain::project::config::open_or_create_project(root.path(), "UTC").unwrap();
    Project {
        store: Store::shared(root.path()).unwrap(),
        _root: root,
    }
}

fn id(value: &Json) -> String {
    value["id"].as_str().unwrap().to_owned()
}

fn by(kind: MapGroupKind, key: Option<&str>) -> MapGroupBy {
    MapGroupBy {
        kind,
        key: key.map(str::to_owned),
    }
}

fn required(predicate: Predicate) -> QueryDocument {
    QueryDocument {
        version: 1,
        clauses: vec![Condition {
            polarity: Polarity::Required,
            predicate,
        }],
        sort: Vec::new(),
    }
}

impl Project {
    /// A note with tags, metadata and links to other notes.
    fn note(&self, title: &str, tags: &[&String], meta: &Json, links: &[&Json]) -> Json {
        let mut content = vec![json!({"type":"text","text":"An opening. "})];
        for target in links {
            content.push(json!({"type":"text","text":"See","marks":[{"type":"link","attrs":{"href":format!("/?note={}", id(target))}}]}));
        }
        let mut header = json!({"type":"page","title":title});
        header
            .as_object_mut()
            .unwrap()
            .extend(meta.as_object().cloned().unwrap_or_default());
        commands::write(
            &self.store,
            json!({"meta":header,"tags":tags,"content":{"document":{"type":"doc","content":[{"type":"paragraph","content":content}]}}}),
            None,
            DAY,
        )
        .unwrap()
    }

    fn map(&self, read: &MapRead<'_>) -> MapResult {
        self.store.read(|tx| super::read(tx, read)).unwrap()
    }
}

fn request<'a>(scope: &'a QueryDocument, group_by: &'a MapGroupBy) -> MapRead<'a> {
    MapRead {
        scope,
        search: None,
        group_by,
        edges: MapEdges::Links,
        mode: MapMode::Notes,
        limit: map::NOTE_LIMIT,
        timezone: jiff::tz::TimeZone::UTC,
    }
}

/// Each group's role, name and notes.
type Groups = Vec<(MapGroupRole, String, usize)>;

fn parts(result: &MapResult) -> (Groups, &[MapNote], usize) {
    let MapResult::Notes {
        groups,
        notes,
        edges,
        ..
    } = result
    else {
        panic!("a notes map")
    };
    (
        groups
            .iter()
            .map(|group| (group.role, group.name.clone(), group.count))
            .collect(),
        notes,
        edges.len(),
    )
}

#[test]
fn a_folders_notes_group_by_tag_and_rank_by_their_links() {
    let project = project();
    let people = create_tag(&project.store, "people").unwrap().id;
    let places = create_tag(&project.store, "places").unwrap().id;
    let draft = create_tag(&project.store, "draft").unwrap().id;
    let ada = project.note("Ada", &[&people, &draft], &json!({}), &[]);
    let paris = project.note("Paris", &[&places, &draft], &json!({}), &[&ada]);
    let babbage = project.note("Babbage", &[&people], &json!({}), &[&ada, &paris]);
    project.note("Loose", &[], &json!({}), &[&ada]);
    // Archived notes and other items are never mapped.
    let gone = project.note("Gone", &[&people], &json!({}), &[&ada]);
    commands::metadata(
        &project.store,
        &id(&gone),
        gone["revision"].as_str(),
        serde_json::Map::from_iter([("state".into(), json!("archived"))]),
        false,
    )
    .unwrap();

    let group_by = by(MapGroupKind::Tag, None);
    let scope = QueryDocument::empty();
    let map = project.map(&request(&scope, &group_by));
    let (groups, notes, edges) = parts(&map);
    // draft and people tie at two notes, so draft comes first by name; it
    // takes Paris too, and people keeps only Babbage.
    assert_eq!(
        groups,
        [
            (MapGroupRole::Value, "draft".into(), 2),
            (MapGroupRole::Value, "people".into(), 1),
            (MapGroupRole::None, "None".into(), 1),
        ]
    );
    // Ada is linked from three notes; Babbage links to two.
    let ranked: Vec<(&str, u32)> = notes
        .iter()
        .map(|note| (note.title.as_str(), note.degree))
        .collect();
    assert_eq!(
        ranked,
        [("Ada", 3), ("Babbage", 2), ("Paris", 2), ("Loose", 1)]
    );
    assert_eq!(edges, 4);
    assert!(notes.iter().all(|note| note.matches));
    assert!(notes.iter().any(|note| note.id == id(&babbage)));

    // A folder of drafts maps only its notes, and draft, on all of them, splits nothing.
    let drafts = required(Predicate::Tag { id: draft });
    let map = project.map(&request(&drafts, &group_by));
    let (groups, notes, edges) = parts(&map);
    assert_eq!(
        groups,
        [
            (MapGroupRole::Value, "people".into(), 1),
            (MapGroupRole::Value, "places".into(), 1),
        ]
    );
    assert_eq!(notes.len(), 2);
    assert_eq!(edges, 1);

    // The search dims what it does not hold.
    let search = required(Predicate::Tag { id: places });
    let mut searched = request(&scope, &group_by);
    searched.search = Some(&search);
    let map = project.map(&searched);
    let (_, notes, _) = parts(&map);
    let lit: Vec<&str> = notes
        .iter()
        .filter(|note| note.matches)
        .map(|note| note.title.as_str())
        .collect();
    assert_eq!(lit, ["Paris"]);
    assert_eq!(id(&paris), notes.iter().find(|n| n.matches).unwrap().id);

    // A limit keeps the best-connected notes and says the rest were left out.
    let mut capped = request(&scope, &group_by);
    capped.limit = 2;
    let MapResult::Notes {
        notes,
        total,
        truncated,
        groups,
        ..
    } = project.map(&capped)
    else {
        unreachable!()
    };
    assert_eq!((notes.len(), total, truncated), (2, 4, true));
    assert_eq!(groups.iter().map(|group| group.count).sum::<usize>(), 4);
}

#[test]
fn properties_folders_and_facets_group_the_same_notes() {
    let project = project();
    let red = create_tag(&project.store, "red").unwrap().id;
    let blue = create_tag(&project.store, "blue").unwrap().id;
    for (index, (status, tags)) in [
        ("draft", vec![&red, &blue]),
        ("draft", vec![&red, &blue]),
        ("done", vec![&red]),
        ("done", vec![&blue]),
        ("", vec![]),
    ]
    .into_iter()
    .enumerate()
    {
        let meta = if status.is_empty() {
            json!({})
        } else {
            json!({ "mood": status })
        };
        project.note(&format!("Note {index}"), &tags, &meta, &[]);
    }
    let scope = QueryDocument::empty();
    let status = by(MapGroupKind::Property, Some("mood"));
    let (groups, ..) = parts(&project.map(&request(&scope, &status)));
    assert_eq!(
        groups,
        [
            (MapGroupRole::Value, "done".into(), 2),
            (MapGroupRole::Value, "draft".into(), 2),
            (MapGroupRole::None, "None".into(), 1),
        ]
    );
    // Every note was made this month, so created dates split nothing.
    let created = by(MapGroupKind::Property, Some("created"));
    let (groups, ..) = parts(&project.map(&request(&scope, &created)));
    assert_eq!(groups, [(MapGroupRole::None, "None".into(), 5)]);

    // A smart folder of red notes is a wedge of its own.
    crate::store::folders::create_folder(
        &project.store,
        &crate::store::folders::NewFolder {
            title: "Red".into(),
            query: serde_json::to_value(required(Predicate::Tag { id: red })).unwrap(),
            calendar_field: None,
            template_id: None,
            placement: Placement::Last,
        },
        DAY,
    )
    .unwrap();
    let folder = by(MapGroupKind::Folder, None);
    let (groups, ..) = parts(&project.map(&request(&scope, &folder)));
    assert_eq!(
        groups,
        [
            (MapGroupRole::Value, "Red".into(), 3),
            (MapGroupRole::None, "None".into(), 2),
        ]
    );

    // As facets, red and blue are used together on two notes.
    let tags = by(MapGroupKind::Tag, None);
    let mut facets = request(&scope, &tags);
    facets.mode = MapMode::Facets;
    let MapResult::Facets {
        facets,
        links,
        total,
    } = project.map(&facets)
    else {
        panic!("a facet map")
    };
    assert_eq!(total, 5);
    let names: Vec<(&str, usize)> = facets
        .iter()
        .map(|facet| (facet.name.as_str(), facet.count))
        .collect();
    assert_eq!(names, [("blue", 3), ("red", 3)]);
    assert_eq!(links.len(), 1);
    assert_eq!(links[0].together, 2);

    // A field the project does not have puts every note in None.
    let missing = by(MapGroupKind::Property, Some("missing"));
    let (groups, ..) = parts(&project.map(&request(&scope, &missing)));
    assert_eq!(groups, [(MapGroupRole::None, "None".into(), 5)]);

    // An invalid query is refused, as every scoped read refuses it.
    let bad = required(Predicate::Field {
        field: "created".into(),
        operator: Comparison::Match,
        value: "soon".into(),
    });
    assert!(
        project
            .store
            .read(|tx| super::read(tx, &request(&bad, &tags)))
            .is_err()
    );
}

#[test]
fn dates_group_by_year_or_by_month_within_one_year() {
    let keys = |dates: &[&str]| {
        let mut facts = MapFacts {
            notes: dates
                .iter()
                .map(|_| NoteFact {
                    id: String::new(),
                    title: String::new(),
                    values: Vec::new(),
                    matches: true,
                })
                .collect(),
            ..MapFacts::default()
        };
        let mut values = Values::default();
        let dated: Vec<(u32, String)> = dates
            .iter()
            .enumerate()
            .map(|(at, date)| (position(at), (*date).to_owned()))
            .collect();
        date_values(&dated, &mut facts, &mut values);
        values
            .list
            .into_iter()
            .map(|value| value.key)
            .collect::<Vec<_>>()
    };
    assert_eq!(
        keys(&["2025-03-01", "2024-12-31", "2025-07-09T10:00"]),
        ["2025", "2024"]
    );
    assert_eq!(keys(&["2025-03-01", "2025-07-09"]), ["2025-03", "2025-07"]);
}

/// A 60,000-note project with 50,000 notes in one folder, two tags and two links each.
fn populate_fixture(tx: &rusqlite::Transaction<'_>) {
    tx.execute_batch("CREATE TEMP TABLE fixture_id(n INTEGER PRIMARY KEY); WITH RECURSIVE ids(n) AS (VALUES(1) UNION ALL SELECT n+1 FROM ids WHERE n<60000) INSERT INTO fixture_id SELECT n FROM ids;
        INSERT INTO entity(id,uuid) SELECT n,printf('01a0e2a0-0000-7000-8000-%012d',n) FROM fixture_id;
        INSERT INTO item(id,header_json,title_sort,created_ms,modified_ms)
        SELECT n,json_object('id',printf('01a0e2a0-0000-7000-8000-%012d',n),'revision',printf('r%d',n),'createdAt','2026-01-01T00:00:00.000Z','modifiedAt','2026-01-01T00:00:00.000Z','meta',json_object('type','page','state','active','title',printf('Page %d',n))),printf('page %d',n),1767225600000,1767225600000 FROM fixture_id;
        INSERT INTO entity(id,uuid) SELECT 100000+n,printf('01a0e2a0-0000-7000-8001-%012d',n) FROM fixture_id WHERE n<=4500;
        INSERT INTO item(id,header_json,title_sort,created_ms,modified_ms)
        SELECT 100000+n,json_object('id',printf('01a0e2a0-0000-7000-8001-%012d',n),'revision',printf('t%d',n),'createdAt','2026-01-01T00:00:00.000Z','modifiedAt','2026-01-01T00:00:00.000Z','meta',json_object('type','tag','state','active','title',printf('tag %d',n))),printf('tag %d',n),1767225600000,1767225600000 FROM fixture_id WHERE n<=4500;
        INSERT INTO entity(id,uuid) VALUES(100000,'01a0e2a0-0000-7000-8002-000000000000');
        INSERT INTO relation(kind,source_id,target_id) SELECT 'tag',n,100001+n%4500 FROM fixture_id;
        INSERT OR IGNORE INTO relation(kind,source_id,target_id) SELECT 'tag',n,100001+(n*7)%30 FROM fixture_id;
        INSERT INTO relation(kind,source_id,target_id) SELECT 'tag',n,100000 FROM fixture_id WHERE n<=50000;
        INSERT INTO relation(kind,source_id,target_id) SELECT 'reference',n,1+(n*31)%60000 FROM fixture_id;
        INSERT OR IGNORE INTO relation(kind,source_id,target_id) SELECT 'reference',n,1+(n*97)%60000 FROM fixture_id WHERE n%3=0;
        ").unwrap();
}

#[test]
#[ignore = "benchmark: cargo test --release --lib store::reads::map::tests::fifty_thousand_note_map -- --ignored --nocapture"]
fn fifty_thousand_note_map() {
    let temporary = tempfile::tempdir().unwrap();
    let mut connection = rusqlite::Connection::open(temporary.path().join("map.sqlite3")).unwrap();
    connection
        .execute_batch("PRAGMA journal_mode=WAL; PRAGMA synchronous=FULL;")
        .unwrap();
    connection.execute_batch(crate::store::SCHEMA).unwrap();
    let tx = connection.transaction().unwrap();
    populate_fixture(&tx);
    tx.commit().unwrap();
    connection.execute_batch("ANALYZE").unwrap();
    let tx = connection.transaction().unwrap();
    let folder = required(Predicate::Tag {
        id: "01a0e2a0-0000-7000-8002-000000000000".into(),
    });
    let tags = by(MapGroupKind::Tag, None);
    for (name, mode) in [("notes", MapMode::Notes), ("facets", MapMode::Facets)] {
        let mut samples = Vec::new();
        for iteration in 0..12 {
            let started = std::time::Instant::now();
            let mut read = request(&folder, &tags);
            read.mode = mode;
            let result = super::read(&tx, &read).unwrap();
            if let MapResult::Notes {
                total,
                notes,
                truncated,
                ..
            } = &result
            {
                assert_eq!((*total, notes.len(), *truncated), (50_000, 5_000, true));
            }
            if iteration >= 2 {
                samples.push(started.elapsed());
            }
        }
        samples.sort();
        println!(
            "map 50k {name}: median {:.1} ms, worst {:.1} ms",
            samples[samples.len() / 2].as_secs_f64() * 1000.0,
            samples[samples.len() - 1].as_secs_f64() * 1000.0
        );
    }
}
