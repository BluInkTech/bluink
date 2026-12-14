// SPDX-License-Identifier: MPL-2.0
// Copyright (c) 2023–2026 BluInk

use super::*;

fn tag(name: &str, count: usize) -> TagUsage {
    TagUsage {
        id: format!("id-{name}"),
        name: name.to_owned(),
        count,
    }
}

/// Notes as lists of tag indexes, from each tag's notes by position.
fn notes(count: usize, tags: &[(usize, std::ops::Range<usize>)]) -> Vec<Vec<u32>> {
    let mut notes = vec![Vec::new(); count];
    for (tag, range) in tags {
        for note in range.clone() {
            notes[note].push(u32::try_from(*tag).unwrap());
        }
    }
    notes
}

fn pairs(found: &[MergeSuggestion]) -> Vec<(&str, &str, MergeReason)> {
    found
        .iter()
        .map(|merge| {
            (
                merge.from.name.as_str(),
                merge.into.name.as_str(),
                merge.reason,
            )
        })
        .collect()
}

#[test]
fn names_equal_after_folding_case_spaces_and_punctuation_merge_into_the_most_used() {
    let tags = [
        tag("Science fiction", 4),
        tag("science-fiction", 9),
        tag("SCIENCE FICTION!", 1),
        tag("Fiction", 3),
    ];
    let found = merges(&tags, &[]);
    assert_eq!(
        pairs(&found),
        [
            ("Science fiction", "science-fiction", MergeReason::SameName),
            ("SCIENCE FICTION!", "science-fiction", MergeReason::SameName),
        ]
    );
    assert_eq!(fold("Rock 'n' Roll"), "rocknroll");
}

#[test]
fn simple_plurals_merge_with_their_singular() {
    let tags = [
        tag("Actor", 10),
        tag("actors", 3),
        tag("box", 1),
        tag("boxes", 4),
        tag("story", 2),
        tag("stories", 2),
        // Too short to tell.
        tag("ox", 1),
        tag("oxs", 1),
    ];
    let found = merges(&tags, &[]);
    assert_eq!(
        pairs(&found),
        [
            ("actors", "Actor", MergeReason::Plural),
            ("box", "boxes", MergeReason::Plural),
            // Equal use keeps the shorter name.
            ("stories", "story", MergeReason::Plural),
        ]
    );
}

#[test]
fn names_of_five_or_more_one_edit_apart_are_spellings() {
    let tags = [
        tag("colour", 8),
        tag("color", 2),
        tag("recieve", 1),
        tag("receive", 5),
        tag("travelling", 3),
        tag("traveling", 4),
        // Shorter names one edit apart are too often different words.
        tag("cats", 2),
        tag("cars", 2),
        // Numbers differ in meaning however close they are.
        tag("1990s", 3),
        tag("1980s", 3),
        // Two edits apart.
        tag("garden", 2),
        tag("gordan", 2),
    ];
    let found = merges(&tags, &[]);
    assert_eq!(
        pairs(&found),
        [
            ("color", "colour", MergeReason::Spelling),
            ("travelling", "traveling", MergeReason::Spelling),
            ("recieve", "receive", MergeReason::Spelling),
        ]
    );
    let chars = |text: &str| text.chars().collect::<Vec<_>>();
    assert!(within_one_edit(&chars("abcde"), &chars("abdce")));
    assert!(within_one_edit(&chars("abcde"), &chars("abcdef")));
    assert!(within_one_edit(&chars("abcde"), &chars("bcde")));
    assert!(!within_one_edit(&chars("abcde"), &chars("abcde")));
    assert!(!within_one_edit(&chars("abcde"), &chars("badce")));
}

#[test]
fn tags_used_together_on_nine_in_ten_of_both_ones_notes_merge() {
    let tags = [
        tag("usa", 10),
        tag("american", 10),
        // On 7 of its 10 notes with american: under nine in ten.
        tag("film", 10),
        // A narrower tag inside a broader one is not the same tag.
        tag("actor", 3),
        tag("people", 40),
        // Too few notes to tell.
        tag("rare", 2),
        // Every one of its 4 notes is tagged usa too, but 4 notes are too few.
        tag("colour theory", 4),
    ];
    let list = notes(
        40,
        &[
            (0, 0..10),
            (1, 1..11),
            (2, 4..14),
            (3, 20..23),
            (4, 0..40),
            (5, 0..2),
            (6, 2..6),
        ],
    );
    // Counts follow the notes.
    for (index, tag) in tags.iter().enumerate() {
        let on = list
            .iter()
            .filter(|note| note.contains(&u32::try_from(index).unwrap()))
            .count();
        assert_eq!(on, tag.count, "{}", tag.name);
    }
    let found = merges(&tags, &list);
    assert_eq!(
        pairs(&found),
        // Equally used, so the tie decides which moves into which.
        [("american", "usa", MergeReason::UsedTogether)]
    );
    assert_eq!(found[0].together, 9);
    assert_eq!(found[0].from.count, 10);
}

#[test]
fn a_pair_is_suggested_once_with_its_first_reason() {
    let tags = [tag("Novels", 3), tag("novel", 3)];
    let list = notes(3, &[(0, 0..3), (1, 0..3)]);
    let found = merges(&tags, &list);
    assert_eq!(pairs(&found), [("Novels", "novel", MergeReason::Plural)]);
    assert_eq!(found[0].together, 3);
}

#[test]
fn tags_on_one_note_and_on_nearly_every_note_are_flagged() {
    let tags = [
        tag("people", 17),
        tag("misc", 16),
        tag("once", 1),
        tag("Alone", 1),
    ];
    let list = notes(20, &[(0, 0..17), (1, 0..16), (2, 4..5), (3, 7..8)]);
    let everything = nearly_everything(&tags, 20);
    assert_eq!(everything, [tag("people", 17), tag("misc", 16)]);
    // Below twenty notes nothing is everywhere.
    assert_eq!(nearly_everything(&[tag("people", 19)], 19), []);
    assert_eq!(used_once(&tags, &list), [(3, 7), (2, 4)]);
}

/// The demo's scale: 4,500 tags, 50,000 notes and about 500,000 edges, with
/// tag use falling off as in real collections.
#[test]
#[ignore = "Large in-memory fixture; run explicitly to measure tag tidying."]
fn tidying_four_thousand_five_hundred_tags_over_fifty_thousand_notes() {
    let words = [
        "history", "science", "people", "films", "novel", "music", "sport", "theatre", "physics",
        "politics", "painting", "poetry",
    ];
    let mut tags: Vec<TagUsage> = (0..4500)
        .map(|n| TagUsage {
            id: format!("{n:08}"),
            name: format!("{} {}", words[n % words.len()], n / words.len()),
            count: 0,
        })
        .collect();
    // A few near-duplicates to find.
    tags[4498].name = "history 0s".into();
    tags[4499].name = "Science-1".into();
    let mut state = 0x2545_f491_4f6c_dd1d_u64;
    let mut next = || {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        state
    };
    let mut list = Vec::with_capacity(50_000);
    for _ in 0..50_000 {
        let mut note: Vec<u32> = (0..10)
            .map(|_| {
                // Skewed: low indexes are used far more than high ones.
                u32::try_from((next() % 4500) * (next() % 4500) / 4500).unwrap()
            })
            .collect();
        note.sort_unstable();
        note.dedup();
        list.push(note);
    }
    for note in &list {
        for tag in note {
            tags[*tag as usize].count += 1;
        }
    }
    let edges: usize = list.iter().map(Vec::len).sum();
    let mut samples = Vec::new();
    for _ in 0..5 {
        let start = std::time::Instant::now();
        let found = merges(&tags, &list);
        let everything = nearly_everything(&tags, list.len());
        let once = used_once(&tags, &list);
        samples.push(start.elapsed());
        assert!(
            found
                .iter()
                .any(|merge| merge.reason == MergeReason::SameName)
        );
        std::hint::black_box((everything, once));
    }
    samples.sort();
    eprintln!(
        "tag tidying: {} tags, {} notes, {edges} edges, median {:.1} ms",
        tags.len(),
        list.len(),
        samples[2].as_secs_f64() * 1000.0
    );
}
