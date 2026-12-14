// SPDX-License-Identifier: MPL-2.0
// Copyright (c) 2023–2026 BluInk

//! A note's connections: the notes it links to and those linking to it, the
//! links among them, and notes to suggest linking, which several of its
//! neighbours link to and it does not. A note everything links to counts for
//! less, so the suggestions are about this note rather than the project.
use serde::Serialize;

/// The most notes linking here that are sent, the most recently edited first;
/// `linked_from` still counts every one.
pub(crate) const LINKED_FROM_LIMIT: usize = 300;
/// The most notes suggested.
pub(crate) const SUGGESTION_LIMIT: usize = 8;
/// A note is suggested only when at least this many neighbours link to it.
pub(crate) const SUGGESTION_MIN_NEIGHBOURS: usize = 2;
/// The candidates, most linked by the neighbours first, whose links are
/// counted before ranking: enough for a note with hundreds of neighbours.
pub(crate) const SUGGESTION_CANDIDATES: usize = 200;

/// A note linked with this one, either way.
#[derive(Clone, Debug, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
#[cfg_attr(test, derive(ts_rs::TS))]
pub(crate) struct ConnectedNote {
    pub(crate) id: String,
    pub(crate) title: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub(crate) summary: Option<String>,
    /// The note links to it, as last saved.
    pub(crate) links_to: bool,
    /// It links to the note.
    pub(crate) links_here: bool,
}

/// A note several neighbours link to and this one does not.
#[derive(Clone, Debug, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
#[cfg_attr(test, derive(ts_rs::TS))]
pub(crate) struct SuggestedNote {
    pub(crate) id: String,
    pub(crate) title: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub(crate) summary: Option<String>,
    /// How many of the note's neighbours link to it.
    pub(crate) neighbours: usize,
    /// How many notes in all link to it.
    pub(crate) linked_from: usize,
}

#[derive(Debug, Default, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
#[cfg_attr(test, derive(ts_rs::TS))]
pub(crate) struct NoteConnections {
    /// Its neighbours, by title: every note it links to, and the notes
    /// linking to it up to `LINKED_FROM_LIMIT`.
    pub(crate) notes: Vec<ConnectedNote>,
    /// How many notes link to it, sent or not.
    pub(crate) linked_from: usize,
    /// Links among the neighbours, each `[from, to]` as indexes into `notes`.
    pub(crate) links: Vec<[usize; 2]>,
    /// Notes to suggest linking, the strongest first.
    pub(crate) suggestions: Vec<SuggestedNote>,
}

/// The strongest suggestions: how many neighbours link to a note, over the
/// square root of how many notes link to it at all.
pub(crate) fn rank_suggestions(
    mut candidates: Vec<SuggestedNote>,
    limit: usize,
) -> Vec<SuggestedNote> {
    #[expect(
        clippy::cast_precision_loss,
        reason = "Counts of notes are far below 2^52."
    )]
    let score =
        |note: &SuggestedNote| note.neighbours as f64 / ((note.linked_from + 1) as f64).sqrt();
    candidates.retain(|note| note.neighbours >= SUGGESTION_MIN_NEIGHBOURS);
    candidates.sort_by(|left, right| {
        score(right)
            .total_cmp(&score(left))
            .then(right.neighbours.cmp(&left.neighbours))
            .then(left.title.cmp(&right.title))
            .then(left.id.cmp(&right.id))
    });
    candidates.truncate(limit);
    candidates
}

#[cfg(test)]
mod tests {
    use super::*;

    fn candidate(title: &str, neighbours: usize, linked_from: usize) -> SuggestedNote {
        SuggestedNote {
            id: title.to_owned(),
            title: title.to_owned(),
            summary: None,
            neighbours,
            linked_from,
        }
    }

    #[test]
    fn a_note_everything_links_to_counts_for_less() {
        let ranked = rank_suggestions(
            vec![
                candidate("World War II", 30, 6000),
                candidate("Organized crime", 9, 40),
                candidate("Once", 1, 0),
            ],
            8,
        );
        let titles: Vec<_> = ranked.iter().map(|note| note.title.as_str()).collect();
        assert_eq!(titles, ["Organized crime", "World War II"]);
    }

    #[test]
    fn ties_go_to_more_neighbours_then_the_title() {
        let ranked = rank_suggestions(
            vec![
                candidate("B", 2, 3),
                candidate("A", 2, 3),
                candidate("C", 4, 15),
            ],
            2,
        );
        let titles: Vec<_> = ranked.iter().map(|note| note.title.as_str()).collect();
        assert_eq!(titles, ["C", "A"]);
    }
}
