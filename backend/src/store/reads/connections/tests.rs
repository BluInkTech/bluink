// SPDX-License-Identifier: MPL-2.0
// Copyright (c) 2023–2026 BluInk

use super::*;
use crate::store::{Store, commands};
use serde_json::{Value as Json, json};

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

impl Project {
    /// A note linking to other notes, by their IDs.
    fn note(&self, title: &str, summary: Option<&str>, links: &[&str]) -> Json {
        let mut content = vec![json!({"type":"text","text":"An opening. "})];
        for target in links {
            content.push(json!({"type":"text","text":"See","marks":[{"type":"link","attrs":{"href":format!("/?note={target}")}}]}));
        }
        let mut meta = json!({"type":"page","title":title});
        if let Some(summary) = summary {
            meta["summary"] = json!(summary);
        }
        commands::write(
            &self.store,
            json!({"meta":meta,"content":{"document":{"type":"doc","content":[{"type":"paragraph","content":content}]}}}),
            None,
            "2026-12-13",
        )
        .unwrap()
    }

    /// Rewrites a note's links, keeping its title.
    fn relink(&self, note: &Json, links: &[&str]) -> Json {
        let mut content = vec![json!({"type":"text","text":"Again. "})];
        for target in links {
            content.push(json!({"type":"text","text":"See","marks":[{"type":"link","attrs":{"href":format!("/?note={target}")}}]}));
        }
        let mut next = note.clone();
        next["content"] =
            json!({"document":{"type":"doc","content":[{"type":"paragraph","content":content}]}});
        commands::write(
            &self.store,
            next,
            Some(note["revision"].as_str().unwrap()),
            "2026-12-13",
        )
        .unwrap()
    }

    fn connections(&self, note: &Json) -> NoteConnections {
        self.store.read(|tx| read(tx, &id(note))).unwrap()
    }
}

#[test]
fn neighbours_either_way_with_the_links_among_them_and_notes_to_suggest() {
    let project = project();
    let shared = project.note("Shared", Some("Both neighbours link here"), &[]);
    let hub = project.note("Hub", None, &[]);
    let out = project.note(
        "Out",
        Some("Linked from the focus"),
        &[&id(&shared), &id(&hub)],
    );
    let focus = project.note("Focus", None, &[&id(&out)]);
    project.note(
        "Back",
        None,
        &[&id(&focus), &id(&out), &id(&shared), &id(&hub)],
    );
    // The hub is linked from everywhere, so it counts for little.
    for index in 0..6 {
        project.note(&format!("Elsewhere {index}"), None, &[&id(&hub)]);
    }
    let both = project.note("Both", None, &[&id(&focus)]);
    project.relink(&focus, &[&id(&out), &id(&both)]);

    let connections = project.connections(&focus);
    let titles: Vec<_> = connections
        .notes
        .iter()
        .map(|note| note.title.as_str())
        .collect();
    assert_eq!(titles, ["Back", "Both", "Out"]);
    let flags: Vec<_> = connections
        .notes
        .iter()
        .map(|note| (note.links_to, note.links_here))
        .collect();
    assert_eq!(flags, [(false, true), (true, true), (true, false)]);
    assert_eq!(
        connections.notes[2].summary.as_deref(),
        Some("Linked from the focus")
    );
    assert_eq!(connections.linked_from, 2);
    // Back links to Out; both are neighbours.
    assert_eq!(connections.links, vec![[0, 2]]);
    let suggested: Vec<_> = connections
        .suggestions
        .iter()
        .map(|note| (note.title.as_str(), note.neighbours, note.linked_from))
        .collect();
    assert_eq!(suggested, [("Shared", 2, 2), ("Hub", 2, 8)]);
    assert_eq!(
        connections.suggestions[0].summary.as_deref(),
        Some("Both neighbours link here")
    );
}

#[test]
fn a_note_nothing_links_with_has_no_connections() {
    let project = project();
    let alone = project.note("Alone", None, &[]);
    assert_eq!(project.connections(&alone), NoteConnections::default());
}

#[test]
fn an_unknown_note_is_not_found() {
    let project = project();
    let missing = "018f2a6e-0000-7000-8000-000000000099";
    let error = project.store.read(|tx| read(tx, missing)).unwrap_err();
    assert!(matches!(error, Error::NotFound), "{error:?}");
}
