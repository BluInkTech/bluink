// SPDX-License-Identifier: MPL-2.0
// Copyright (c) 2023–2026 BluInk

use super::*;
use serde_json::json;

/// Notes named `n0`, `n1`… holding the values named by letter.
fn facts(notes: &[&str], values: &str) -> MapFacts {
    let mut facts = MapFacts {
        values: values
            .chars()
            .map(|letter| FacetValue {
                key: letter.to_string(),
                name: letter.to_uppercase().to_string(),
            })
            .collect(),
        notes: notes
            .iter()
            .enumerate()
            .map(|(at, held)| NoteFact {
                id: format!("n{at}"),
                title: format!("Note {at}"),
                values: held
                    .chars()
                    .map(|letter| {
                        u32::try_from(values.chars().position(|value| value == letter).unwrap())
                            .unwrap()
                    })
                    .collect(),
                matches: true,
            })
            .collect(),
        ..MapFacts::default()
    };
    dedup_values(&mut facts);
    facts
}

fn groups(result: &MapResult) -> Vec<(MapGroupRole, &str, usize, usize)> {
    let MapResult::Notes { groups, .. } = result else {
        panic!("a notes map")
    };
    groups
        .iter()
        .map(|group| (group.role, group.key.as_str(), group.count, group.holding))
        .collect()
}

fn notes(result: &MapResult) -> &[MapNote] {
    let MapResult::Notes { notes, .. } = result else {
        panic!("a notes map")
    };
    notes
}

#[test]
fn settings_name_a_facet_and_keep_to_their_shape() {
    let settings = |mut value: serde_json::Value| -> Result<(), String> {
        value["kind"] = json!("map");
        let settings: super::super::folders::ViewSettings =
            serde_json::from_value(value).map_err(|error| error.to_string())?;
        settings.validate()
    };
    for good in [
        json!({"groupBy":{"kind":"tag"},"edges":"links","mode":"notes"}),
        json!({"groupBy":{"kind":"tag"},"edges":"none","mode":"facets"}),
        json!({"groupBy":{"kind":"property","key":"status"},"edges":"links","mode":"notes"}),
        json!({"groupBy":{"kind":"folder"},"edges":"links","mode":"notes"}),
    ] {
        settings(good.clone()).unwrap_or_else(|error| panic!("{good}: {error}"));
    }
    for bad in [
        json!({"groupBy":{"kind":"tag","key":"x"},"edges":"links","mode":"notes"}),
        json!({"groupBy":{"kind":"folder","key":"x"},"edges":"links","mode":"notes"}),
        json!({"groupBy":{"kind":"property"},"edges":"links","mode":"notes"}),
        json!({"groupBy":{"kind":"property","key":""},"edges":"links","mode":"notes"}),
        json!({"groupBy":{"kind":"property","key":"meta.status"},"edges":"links","mode":"notes"}),
        json!({"groupBy":{"kind":"label"},"edges":"links","mode":"notes"}),
        json!({"groupBy":{"kind":"tag"},"edges":"tags","mode":"notes"}),
        json!({"groupBy":{"kind":"tag"},"edges":"links","mode":"graph"}),
        json!({"groupBy":{"kind":"tag"},"mode":"notes"}),
        json!({"groupBy":{"kind":"tag"},"edges":"links","mode":"notes","zoom":2}),
        json!({"groupBy":{"kind":"tag","depth":1},"edges":"links","mode":"notes"}),
    ] {
        assert!(settings(bad.clone()).is_err(), "{bad}");
    }
}

#[test]
fn wedges_are_chosen_largest_first_and_each_note_joins_the_largest_it_can() {
    // a: 4 notes, b: 3 (two shared with a), c: 2, d: held by every note.
    let map = notes_map(
        &facts(&["abd", "abd", "ad", "ad", "bd", "cd", "cd", "d"], "abcd"),
        MapEdges::Links,
        NOTE_LIMIT,
    );
    assert_eq!(
        groups(&map),
        [
            (MapGroupRole::Value, "a", 4, 4),
            // Two of b's notes went to a; b keeps the note only it holds.
            (MapGroupRole::Value, "c", 2, 2),
            (MapGroupRole::Value, "b", 1, 3),
            // d is on every note, so it splits nothing: its last note has no wedge.
            (MapGroupRole::None, "", 1, 1),
        ]
    );
    let MapResult::Notes { groups, total, .. } = &map else {
        unreachable!()
    };
    assert_eq!(*total, 8);
    assert!((groups.iter().map(|group| group.share).sum::<f64>() - 1.0).abs() < 1e-9);
    let by_id = |id: &str| notes(&map).iter().find(|note| note.id == id).unwrap().group;
    assert_eq!(by_id("n0"), 0);
    assert_eq!(by_id("n4"), 2);
    assert_eq!(by_id("n7"), 3);
}

#[test]
fn values_past_the_twelfth_wedge_are_other() {
    let letters = "abcdefghijklmn";
    // Each letter on its own note, the first letters on more notes.
    let mut held: Vec<String> = Vec::new();
    for (at, letter) in letters.chars().enumerate() {
        for _ in 0..(letters.len() - at) {
            held.push(letter.to_string());
        }
    }
    held.push(String::new());
    let held: Vec<&str> = held.iter().map(String::as_str).collect();
    let map = notes_map(&facts(&held, letters), MapEdges::None, NOTE_LIMIT);
    let found = groups(&map);
    assert_eq!(found.len(), GROUP_LIMIT + 2);
    assert_eq!(found[0], (MapGroupRole::Value, "a", 14, 14));
    assert_eq!(found[11], (MapGroupRole::Value, "l", 3, 3));
    // m and n (2 + 1 notes) are Other; the untagged note is None.
    assert_eq!(found[12], (MapGroupRole::Other, "", 3, 3));
    assert_eq!(found[13], (MapGroupRole::None, "", 1, 1));
}

#[test]
fn notes_rank_by_degree_and_the_cap_keeps_the_best_connected() {
    let mut input = facts(&["a", "a", "b", "b", "", ""], "ab");
    // n3 links to three notes, n1 to two, the rest to one or none.
    input.links = vec![(3, 0), (3, 1), (5, 3), (1, 2), (0, 3)];
    let map = notes_map(&input, MapEdges::Links, 3);
    let kept: Vec<(&str, u32, u32)> = notes(&map)
        .iter()
        .map(|note| (note.id.as_str(), note.rank, note.degree))
        .collect();
    // Equal degrees keep the store's order.
    assert_eq!(kept, [("n3", 0, 3), ("n1", 1, 2), ("n0", 2, 1)]);
    let MapResult::Notes {
        edges,
        total,
        truncated,
        groups,
        ..
    } = &map
    else {
        unreachable!()
    };
    assert_eq!((*total, *truncated), (6, true));
    // Groups still count every note.
    assert_eq!(groups.iter().map(|group| group.count).sum::<usize>(), 6);
    // Only edges between kept notes, by rank, once each.
    assert_eq!(
        edges,
        &[
            MapEdge {
                source: 0,
                target: 1
            },
            MapEdge {
                source: 0,
                target: 2
            },
        ]
    );
    // Without edges the ranks are the same, and none are sent.
    let plain = notes_map(&input, MapEdges::None, 3);
    let MapResult::Notes { edges, .. } = &plain else {
        unreachable!()
    };
    assert_eq!(edges, &[] as &[MapEdge]);
    assert_eq!(notes(&plain)[0].id, "n3");
}

#[test]
fn edges_past_the_cap_are_left_out_and_said_so() {
    let size = 200;
    let mut input = facts(&vec![""; size], "");
    for a in 0..size {
        for b in a + 1..size {
            input
                .links
                .push((u32::try_from(a).unwrap(), u32::try_from(b).unwrap()));
        }
    }
    let map = notes_map(&input, MapEdges::Links, NOTE_LIMIT);
    let MapResult::Notes {
        edges,
        edges_truncated,
        ..
    } = &map
    else {
        unreachable!()
    };
    assert_eq!(edges.len(), EDGE_LIMIT);
    assert!(*edges_truncated);
}

#[test]
fn the_same_facts_make_the_same_map() {
    let mut input = facts(&["ab", "b", "c", "bc", "a"], "abc");
    input.links = vec![(0, 1), (2, 3)];
    assert_eq!(
        notes_map(&input, MapEdges::Links, NOTE_LIMIT),
        notes_map(&input, MapEdges::Links, NOTE_LIMIT)
    );
}

#[test]
fn facets_link_when_notes_use_them_together() {
    // a and b travel together on three notes; c meets a once; d is everywhere.
    let map = facets_map(&facts(
        &["abd", "abd", "abd", "acd", "cd", "cd", "d"],
        "abcd",
    ));
    let MapResult::Facets {
        facets,
        links,
        total,
    } = &map
    else {
        panic!("a facet map")
    };
    assert_eq!(*total, 7);
    let keys: Vec<(&str, usize)> = facets
        .iter()
        .map(|facet| (facet.key.as_str(), facet.count))
        .collect();
    assert_eq!(keys, [("a", 4), ("b", 3), ("c", 3)]);
    // a–c meet only once, under the least together.
    assert_eq!(
        links,
        &[MapLink {
            a: 0,
            b: 1,
            together: 3
        }]
    );
}

#[test]
fn facet_maps_keep_the_most_used_facets() {
    let letters: String = (0..FACET_LIMIT + 10)
        .map(|at| char::from_u32(0x4e00 + u32::try_from(at).unwrap()).unwrap())
        .collect();
    let held: Vec<String> = letters
        .chars()
        .enumerate()
        .map(|(at, letter)| letter.to_string().repeat(1 + at % 3))
        .collect();
    let mut notes: Vec<&str> = held.iter().map(String::as_str).collect();
    notes.push("");
    let MapResult::Facets { facets, .. } = facets_map(&facts(&notes, &letters)) else {
        unreachable!()
    };
    assert_eq!(facets.len(), FACET_LIMIT);
}
