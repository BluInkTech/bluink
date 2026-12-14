// SPDX-License-Identifier: MPL-2.0
// Copyright (c) 2023–2026 BluInk

//! Tidying suggestions for tags, worked out from the catalogue and the notes'
//! tag edges: tags likely to be the same, tags used once and tags on nearly
//! every note. Nothing here changes data; the writer decides.
//!
//! Name rules use indexes rather than comparing every pair: names are grouped
//! by a folded key, plurals are looked up by suffix, and spellings one edit
//! apart meet in a symmetric-deletion index. Tags used together are counted
//! only between tags whose sizes could pass the rule.
use serde::Serialize;
use std::collections::{HashMap, HashSet};

/// At most this many merges are suggested at once, the likeliest first.
pub(crate) const MAX_MERGES: usize = 50;
/// A spelling one edit away counts only for folded names at least this long.
const SPELLING_LENGTH: usize = 5;
/// Tags used together on at least this share of the smaller tag's notes…
const TOGETHER_SMALLER: (usize, usize) = (9, 10);
/// …and of the larger tag's too: two tags that nearly always travel together
/// in both directions are likely one idea. A narrower tag inside a broader
/// one (actor inside people), or two tags a few notes happen to share, is not.
const TOGETHER_LARGER: (usize, usize) = (9, 10);
/// The fewest notes the smaller tag of a pair used together is on, so a
/// handful of notes never makes two tags look the same.
const TOGETHER_MIN_NOTES: usize = 5;
/// A tag on at least this share of the active notes adds nothing to browsing…
const EVERYWHERE_SHARE: (usize, usize) = (4, 5);
/// …once there are at least this many notes.
const EVERYWHERE_MIN_NOTES: usize = 20;

/// An active tag and how many active notes it is on.
#[derive(Clone, Debug, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
#[cfg_attr(test, derive(ts_rs::TS))]
pub(crate) struct TagUsage {
    pub(crate) id: String,
    pub(crate) name: String,
    pub(crate) count: usize,
}

/// Why two tags look like one.
#[derive(Clone, Copy, Debug, Serialize, PartialEq, Eq, PartialOrd, Ord)]
#[serde(rename_all = "snake_case")]
#[cfg_attr(test, derive(ts_rs::TS))]
pub(crate) enum MergeReason {
    /// The names differ only in case, spaces or punctuation.
    SameName,
    /// One name is the other's simple English plural (s, es, ies).
    Plural,
    /// The names are one letter apart: added, removed, changed or swapped.
    Spelling,
    /// Nearly every note with the smaller tag also has the larger.
    UsedTogether,
}

/// Merge `from`, the less used, into `into`.
#[derive(Clone, Debug, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
#[cfg_attr(test, derive(ts_rs::TS))]
pub(crate) struct MergeSuggestion {
    pub(crate) from: TagUsage,
    pub(crate) into: TagUsage,
    pub(crate) reason: MergeReason,
    /// How many active notes have both tags.
    pub(crate) together: usize,
}

/// The note a tag used once is on.
#[derive(Clone, Debug, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
#[cfg_attr(test, derive(ts_rs::TS))]
pub(crate) struct NoteReference {
    pub(crate) id: String,
    pub(crate) title: String,
}

#[derive(Clone, Debug, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
#[cfg_attr(test, derive(ts_rs::TS))]
pub(crate) struct UsedOnce {
    pub(crate) tag: TagUsage,
    pub(crate) note: NoteReference,
}

/// Every suggestion, each group bounded, with how many there are in all.
#[derive(Clone, Debug, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
#[cfg_attr(test, derive(ts_rs::TS))]
pub(crate) struct TagTidying {
    pub(crate) merges: Vec<MergeSuggestion>,
    pub(crate) merges_total: usize,
    pub(crate) used_once: Vec<UsedOnce>,
    pub(crate) used_once_total: usize,
    pub(crate) on_nearly_everything: Vec<TagUsage>,
    /// The active notes the shares are of.
    pub(crate) notes: usize,
}

/// A name as compared: lowercase letters and digits only.
pub(crate) fn fold(name: &str) -> String {
    name.chars()
        .flat_map(char::to_lowercase)
        .filter(|character| character.is_alphanumeric())
        .collect()
}

/// The digits of a name in order: names differing in them, such as two
/// decades, are different things however close they are.
fn digits(key: &str) -> String {
    key.chars().filter(char::is_ascii_digit).collect()
}

/// The optimal-string-alignment distance between two keys, stopping early
/// once it exceeds one.
fn within_one_edit(left: &[char], right: &[char]) -> bool {
    if left.len().abs_diff(right.len()) > 1 {
        return false;
    }
    let start = left.iter().zip(right).take_while(|(a, b)| a == b).count();
    let (left, right) = (&left[start..], &right[start..]);
    let end = left
        .iter()
        .rev()
        .zip(right.iter().rev())
        .take_while(|(a, b)| a == b)
        .count()
        .min(left.len().min(right.len()));
    let (left, right) = (&left[..left.len() - end], &right[..right.len() - end]);
    match (left.len(), right.len()) {
        (1, 0 | 1) | (0, 1) => true,
        (2, 2) => left[0] == right[1] && left[1] == right[0],
        _ => false,
    }
}

/// Which tag of a pair to keep comes first: the more used; between equals,
/// the shorter and then the earlier name.
fn preference(tag: &TagUsage) -> (std::cmp::Reverse<usize>, usize, &str) {
    (
        std::cmp::Reverse(tag.count),
        tag.name.chars().count(),
        tag.name.as_str(),
    )
}

fn keeps_left(tags: &[TagUsage], left: usize, right: usize) -> bool {
    preference(&tags[left]) <= preference(&tags[right])
}

struct Merges<'a> {
    tags: &'a [TagUsage],
    seen: HashSet<(usize, usize)>,
    found: Vec<(MergeReason, usize, usize, usize)>,
}

impl Merges<'_> {
    fn add(&mut self, reason: MergeReason, left: usize, right: usize, together: usize) {
        if left == right || !self.seen.insert((left.min(right), left.max(right))) {
            return;
        }
        let (into, from) = if keeps_left(self.tags, left, right) {
            (left, right)
        } else {
            (right, left)
        };
        self.found.push((reason, from, into, together));
    }
}

impl Merges<'_> {
    /// Same names, one group per folded key with each member into the most
    /// used, then plurals among the groups. Returns each key with its group's
    /// most used tag, sorted.
    fn names(&mut self) -> Vec<(String, usize)> {
        let tags = self.tags;
        // Same name: one group per folded key, each member into the most used.
        let mut groups: HashMap<String, Vec<usize>> = HashMap::new();
        for (index, tag) in tags.iter().enumerate() {
            let key = fold(&tag.name);
            if !key.is_empty() {
                groups.entry(key).or_default().push(index);
            }
        }
        let mut keys: Vec<(String, usize)> = Vec::with_capacity(groups.len());
        for (key, members) in &mut groups {
            members.sort_by(|left, right| preference(&tags[*left]).cmp(&preference(&tags[*right])));
            for member in &members[1..] {
                self.add(MergeReason::SameName, members[0], *member, 0);
            }
            keys.push((key.clone(), members[0]));
        }
        keys.sort();
        let representative: HashMap<&str, usize> =
            keys.iter().map(|(key, tag)| (key.as_str(), *tag)).collect();
        // Plurals: look up each key's plural forms.
        for (key, tag) in &keys {
            if key.chars().count() < 3 {
                continue;
            }
            let mut plurals = vec![format!("{key}s"), format!("{key}es")];
            if let Some(stem) = key.strip_suffix('y') {
                plurals.push(format!("{stem}ies"));
            }
            for plural in plurals {
                if let Some(other) = representative.get(plural.as_str()) {
                    self.add(MergeReason::Plural, *tag, *other, 0);
                }
            }
        }
        keys
    }

    /// Keys sharing a key or a one-letter deletion are candidates, checked
    /// for one edit.
    fn spellings(&mut self, keys: &[(String, usize)]) {
        // Spellings: keys sharing a key or a one-letter deletion are candidates,
        // checked for one edit.
        let mut deletions: HashMap<String, Vec<usize>> = HashMap::new();
        let characters: Vec<Vec<char>> =
            keys.iter().map(|(key, _)| key.chars().collect()).collect();
        for (position, chars) in characters.iter().enumerate() {
            if chars.len() < SPELLING_LENGTH {
                continue;
            }
            deletions
                .entry(keys[position].0.clone())
                .or_default()
                .push(position);
            for skip in 0..chars.len() {
                let variant: String = chars
                    .iter()
                    .enumerate()
                    .filter(|(at, _)| *at != skip)
                    .map(|(_, character)| *character)
                    .collect();
                let entry = deletions.entry(variant).or_default();
                if entry.last() != Some(&position) {
                    entry.push(position);
                }
            }
        }
        let mut candidates: Vec<(usize, usize)> = deletions
            .values()
            .filter(|positions| positions.len() > 1)
            .flat_map(|positions| {
                positions.iter().enumerate().flat_map(move |(at, left)| {
                    positions[at + 1..].iter().map(move |right| (*left, *right))
                })
            })
            .collect();
        candidates.sort_unstable();
        candidates.dedup();
        for (left, right) in candidates {
            let (a, b) = (&characters[left], &characters[right]);
            if a.len().min(b.len()) >= SPELLING_LENGTH
                && digits(&keys[left].0) == digits(&keys[right].0)
                && within_one_edit(a, b)
            {
                self.add(MergeReason::Spelling, keys[left].1, keys[right].1, 0);
            }
        }
    }

    /// List pairs only between tags whose sizes could pass, then count each
    /// by sorting the list.
    fn used_together(&mut self, notes: &[Vec<u32>]) {
        let tags = self.tags;
        // Used together: list pairs only between tags whose sizes could pass,
        // then count each by sorting the list.
        let mut together: Vec<u64> = Vec::new();
        let everywhere: HashSet<usize> = nearly_everything_indexes(tags, notes.len());
        let mut eligible: Vec<u32> = Vec::new();
        for note in notes {
            eligible.clear();
            eligible.extend(note.iter().copied().filter(|tag| {
                let index = *tag as usize;
                tags[index].count >= TOGETHER_MIN_NOTES && !everywhere.contains(&index)
            }));
            eligible.sort_unstable_by_key(|tag| (tags[*tag as usize].count, *tag));
            for (at, small) in eligible.iter().enumerate() {
                let size = tags[*small as usize].count;
                for large in &eligible[at + 1..] {
                    if tags[*large as usize].count * TOGETHER_LARGER.0 > size * TOGETHER_LARGER.1 {
                        break;
                    }
                    together.push(u64::from(*small) << 32 | u64::from(*large));
                }
            }
        }
        together.sort_unstable();
        for run in together.chunk_by(|left, right| left == right) {
            let count = run.len();
            let (small, large) = ((run[0] >> 32) as usize, (run[0] & 0xffff_ffff) as usize);
            let (lesser, greater) = (
                tags[small].count.min(tags[large].count),
                tags[small].count.max(tags[large].count),
            );
            if count * TOGETHER_SMALLER.1 >= lesser * TOGETHER_SMALLER.0
                && count * TOGETHER_LARGER.1 >= greater * TOGETHER_LARGER.0
            {
                self.add(MergeReason::UsedTogether, small, large, count);
            }
        }
    }

    /// Name pairs report how many notes have both too; then the likeliest
    /// first.
    fn finish(self, notes: &[Vec<u32>]) -> Vec<MergeSuggestion> {
        let tags = self.tags;
        // Name pairs report how many notes have both too.
        let mut by_tag: HashMap<usize, HashSet<usize>> = HashMap::new();
        let named: HashSet<usize> = self
            .found
            .iter()
            .filter(|(reason, ..)| *reason != MergeReason::UsedTogether)
            .flat_map(|(_, from, into, _)| [*from, *into])
            .collect();
        if !named.is_empty() {
            for (note, list) in notes.iter().enumerate() {
                for tag in list {
                    if named.contains(&(*tag as usize)) {
                        by_tag.entry(*tag as usize).or_default().insert(note);
                    }
                }
            }
        }
        let mut found = self.found;
        for (reason, from, into, together) in &mut found {
            if *reason != MergeReason::UsedTogether
                && let (Some(left), Some(right)) = (by_tag.get(from), by_tag.get(into))
            {
                *together = left.intersection(right).count();
            }
        }
        found.sort_by(|left, right| {
            let size = |(_, from, into, _): &(MergeReason, usize, usize, usize)| {
                tags[*from].count + tags[*into].count
            };
            left.0
                .cmp(&right.0)
                .then(size(right).cmp(&size(left)))
                .then_with(|| tags[left.1].name.cmp(&tags[right.1].name))
        });
        found
            .into_iter()
            .map(|(reason, from, into, together)| MergeSuggestion {
                from: tags[from].clone(),
                into: tags[into].clone(),
                reason,
                together,
            })
            .collect()
    }
}

/// Pairs of tags likely to be one, each once with its first reason, the
/// likeliest first: by reason, then by how many notes the pair covers.
/// `notes` lists each active note's tags as indexes into `tags`.
pub(crate) fn merges(tags: &[TagUsage], notes: &[Vec<u32>]) -> Vec<MergeSuggestion> {
    let mut merges = Merges {
        tags,
        seen: HashSet::new(),
        found: Vec::new(),
    };
    let keys = merges.names();
    merges.spellings(&keys);
    merges.used_together(notes);
    merges.finish(notes)
}

fn nearly_everything_indexes(tags: &[TagUsage], notes: usize) -> HashSet<usize> {
    if notes < EVERYWHERE_MIN_NOTES {
        return HashSet::new();
    }
    tags.iter()
        .enumerate()
        .filter(|(_, tag)| tag.count * EVERYWHERE_SHARE.1 >= notes * EVERYWHERE_SHARE.0)
        .map(|(index, _)| index)
        .collect()
}

/// Tags on at least four in five of `notes` active notes, once there are
/// twenty, the most used first.
pub(crate) fn nearly_everything(tags: &[TagUsage], notes: usize) -> Vec<TagUsage> {
    let mut found: Vec<_> = nearly_everything_indexes(tags, notes)
        .into_iter()
        .map(|index| tags[index].clone())
        .collect();
    found.sort_by(|left, right| {
        right
            .count
            .cmp(&left.count)
            .then(left.name.cmp(&right.name))
    });
    found
}

/// The tags on exactly one note, by name, each with the position of its note.
pub(crate) fn used_once(tags: &[TagUsage], notes: &[Vec<u32>]) -> Vec<(usize, usize)> {
    let mut found: HashMap<usize, usize> = HashMap::new();
    for (position, note) in notes.iter().enumerate() {
        for tag in note {
            if tags[*tag as usize].count == 1 {
                found.insert(*tag as usize, position);
            }
        }
    }
    let mut found: Vec<_> = found.into_iter().collect();
    found.sort_by(|left, right| {
        tags[left.0]
            .name
            .to_lowercase()
            .cmp(&tags[right.0].name.to_lowercase())
            .then(left.0.cmp(&right.0))
    });
    found
}

#[cfg(test)]
mod tests;
