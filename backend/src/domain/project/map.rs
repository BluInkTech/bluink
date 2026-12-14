// SPDX-License-Identifier: MPL-2.0
// Copyright (c) 2023–2026 BluInk

//! The map view: a folder's notes as dots in wedges by one facet, ringed by
//! how connected each note is, or a map of the facets themselves joined by
//! how often notes use them together. Rust groups, ranks and links from
//! supplied facts; the browser only lays out and draws what it is sent.
use serde::{Deserialize, Serialize};

/// The most wedges a notes map has before the rest go to Other.
pub(crate) const GROUP_LIMIT: usize = 12;
/// The most notes a notes map sends; groups still count every note.
pub(crate) const NOTE_LIMIT: usize = 5_000;
/// The most edges a notes map sends, between the best-connected notes first.
pub(crate) const EDGE_LIMIT: usize = 10_000;
/// The most facets a facet map sends, the most used first.
pub(crate) const FACET_LIMIT: usize = 150;
/// The most links a facet map sends, the strongest first.
pub(crate) const LINK_LIMIT: usize = 1_000;
/// Two facets are linked when at least this many notes use both…
const LINK_MIN_TOGETHER: usize = 2;
/// …and that is at least this share of the smaller facet's notes.
const LINK_MIN_SHARE: (usize, usize) = (1, 10);
/// The longest property key a map groups by.
const FIELD_LENGTH: usize = 128;

/// What splits a map into wedges, or what its facets are.
#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
#[cfg_attr(test, derive(ts_rs::TS))]
pub(crate) enum MapGroupKind {
    /// The note's tags.
    Tag,
    /// The values of the property `key`; dates by year, or by month when
    /// every dated note falls in one year.
    Property,
    /// The smart folders the note is in.
    Folder,
}

/// What a notes map draws between dots.
#[derive(Clone, Copy, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
#[cfg_attr(test, derive(ts_rs::TS))]
pub(crate) enum MapEdges {
    /// Page links between notes.
    #[default]
    Links,
    None,
}

/// Whether the dots are notes or the facets themselves.
#[derive(Clone, Copy, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
#[cfg_attr(test, derive(ts_rs::TS))]
pub(crate) enum MapMode {
    #[default]
    Notes,
    Facets,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub(crate) struct MapGroupBy {
    pub(crate) kind: MapGroupKind,
    /// A property's key for `property`, such as `status` or `created`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub(crate) key: Option<String>,
}

impl MapGroupBy {
    pub(crate) fn validate(&self) -> Result<(), String> {
        match (self.kind, self.key.as_deref()) {
            (MapGroupKind::Tag | MapGroupKind::Folder, None) => Ok(()),
            (MapGroupKind::Tag | MapGroupKind::Folder, Some(_)) => {
                Err("Grouping by tags or folders takes no key.".into())
            }
            (MapGroupKind::Property, Some(key))
                if !key.is_empty()
                    && key.len() <= FIELD_LENGTH
                    && !key.contains(char::is_control)
                    && !key.starts_with("meta.") =>
            {
                Ok(())
            }
            (MapGroupKind::Property, _) => Err("Choose a property to group by.".into()),
        }
    }
}

/// A facet value as the store found it: its key and what it is called.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct FacetValue {
    pub(crate) key: String,
    pub(crate) name: String,
}

/// A note in scope, in the store's order (by title, then ID).
#[derive(Clone, Debug)]
pub(crate) struct NoteFact {
    pub(crate) id: String,
    pub(crate) title: String,
    /// The facet values the note holds, as indexes into `MapFacts::values`.
    pub(crate) values: Vec<u32>,
    /// Whether the search holds it; every note does without a search.
    pub(crate) matches: bool,
}

/// Everything a map is made from, read by the store in one snapshot.
#[derive(Clone, Debug, Default)]
pub(crate) struct MapFacts {
    pub(crate) notes: Vec<NoteFact>,
    pub(crate) values: Vec<FacetValue>,
    /// Page links between notes in scope, as note indexes, either way round.
    pub(crate) links: Vec<(u32, u32)>,
}

/// Whether a wedge holds one facet value or what is left.
#[derive(Clone, Copy, Debug, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
#[cfg_attr(test, derive(ts_rs::TS))]
pub(crate) enum MapGroupRole {
    Value,
    /// Notes whose values made no wedge of their own.
    Other,
    /// Notes with no value of the facet.
    None,
}

/// A wedge: its facet value, the notes placed in it and their share of the map.
#[derive(Clone, Debug, Serialize, PartialEq)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub(crate) struct MapGroup {
    pub(crate) role: MapGroupRole,
    /// The value's key: a tag's or a folder's ID, or a property's value;
    /// empty for Other and None.
    pub(crate) key: String,
    pub(crate) name: String,
    /// The notes placed in this wedge.
    pub(crate) count: usize,
    /// The notes holding the value, some of which a larger wedge took.
    pub(crate) holding: usize,
    /// `count` over the map's notes, from 0 to 1.
    pub(crate) share: f64,
}

#[derive(Clone, Debug, Serialize, PartialEq, Eq)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub(crate) struct MapNote {
    pub(crate) id: String,
    pub(crate) title: String,
    /// Its wedge, as an index into `groups`.
    pub(crate) group: u32,
    /// 0 for the best-connected note of the map, then by degree, title and ID.
    pub(crate) rank: u32,
    /// How many notes it is joined to.
    pub(crate) degree: u32,
    /// Whether the search holds it.
    pub(crate) matches: bool,
}

/// Two notes joined, as indexes into `notes`.
#[derive(Clone, Copy, Debug, Serialize, PartialEq, Eq)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub(crate) struct MapEdge {
    pub(crate) source: u32,
    pub(crate) target: u32,
}

#[derive(Clone, Debug, Serialize, PartialEq, Eq)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub(crate) struct MapFacet {
    pub(crate) key: String,
    pub(crate) name: String,
    /// The notes holding it.
    pub(crate) count: usize,
}

/// Two facets used together, as indexes into `facets`.
#[derive(Clone, Copy, Debug, Serialize, PartialEq, Eq)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub(crate) struct MapLink {
    pub(crate) a: u32,
    pub(crate) b: u32,
    /// The notes holding both.
    pub(crate) together: usize,
}

#[derive(Clone, Debug, Serialize, PartialEq)]
#[serde(tag = "mode", rename_all = "snake_case")]
#[cfg_attr(test, derive(ts_rs::TS))]
pub(crate) enum MapResult {
    #[serde(rename_all = "camelCase")]
    Notes {
        /// Wedges by size, largest first, then Other and None.
        groups: Vec<MapGroup>,
        /// The best-connected notes, by rank, at most the limit.
        notes: Vec<MapNote>,
        edges: Vec<MapEdge>,
        /// Every note in scope.
        total: usize,
        /// Whether notes beyond the limit were left out.
        truncated: bool,
        /// Whether edges beyond `EDGE_LIMIT` were left out.
        edges_truncated: bool,
    },
    Facets {
        /// The most used facets, most used first.
        facets: Vec<MapFacet>,
        /// Facets used together, strongest first.
        links: Vec<MapLink>,
        /// Every note in scope.
        total: usize,
    },
}

/// How many notes hold each value, once each.
fn holding(facts: &MapFacts) -> Vec<usize> {
    let mut counts = vec![0; facts.values.len()];
    for note in &facts.notes {
        for value in &note.values {
            counts[*value as usize] += 1;
        }
    }
    counts
}

/// Values every note holds split nothing, so they are left out; a map of one note keeps them.
fn splitting(counts: &[usize], total: usize) -> Vec<bool> {
    counts
        .iter()
        .map(|count| *count > 0 && (*count < total || total == 1))
        .collect()
}

/// Larger first, then by name and key, so equal counts always order alike.
fn by_size<'a>(
    facts: &'a MapFacts,
    count: impl Fn(usize) -> usize + 'a,
) -> impl Fn(&usize, &usize) -> std::cmp::Ordering + 'a {
    move |left, right| {
        count(*right)
            .cmp(&count(*left))
            .then_with(|| {
                facts.values[*left]
                    .name
                    .to_lowercase()
                    .cmp(&facts.values[*right].name.to_lowercase())
            })
            .then_with(|| facts.values[*left].key.cmp(&facts.values[*right].key))
    }
}

/// Each note's neighbours, once each, as undirected pairs `(low, high)`.
fn neighbour_pairs(facts: &MapFacts) -> Vec<(u32, u32)> {
    let mut pairs: Vec<u64> = Vec::new();
    let mut push = |a: u32, b: u32| {
        if a != b {
            let (low, high) = (a.min(b), a.max(b));
            pairs.push(u64::from(low) << 32 | u64::from(high));
        }
    };
    for (a, b) in &facts.links {
        push(*a, *b);
    }
    pairs.sort_unstable();
    pairs.dedup();
    pairs
        .into_iter()
        .map(|pair| ((pair >> 32) as u32, (pair & 0xffff_ffff) as u32))
        .collect()
}

#[expect(
    clippy::cast_precision_loss,
    reason = "A share of at most a few million notes is exact enough."
)]
fn share(count: usize, total: usize) -> f64 {
    if total == 0 {
        0.0
    } else {
        count as f64 / total as f64
    }
}

fn index(value: usize) -> u32 {
    u32::try_from(value).unwrap_or(u32::MAX)
}

/// Wedges chosen greedily and largest first: the value with the most notes
/// not yet placed makes the next wedge, so every wedge is as large as it can
/// be. Returns the chosen values and each note's wedge, if it has one.
fn choose_groups(
    facts: &MapFacts,
    counts: &[usize],
    splits: &[bool],
) -> (Vec<usize>, Vec<Option<u32>>) {
    // Which notes hold each value, to take them as a wedge is chosen.
    let mut holders: Vec<Vec<u32>> = vec![Vec::new(); facts.values.len()];
    for (at, note) in facts.notes.iter().enumerate() {
        for value in &note.values {
            if splits[*value as usize] {
                holders[*value as usize].push(index(at));
            }
        }
    }
    let mut remaining: Vec<usize> = holders.iter().map(Vec::len).collect();
    let mut placed: Vec<Option<u32>> = vec![None; facts.notes.len()];
    let mut chosen: Vec<usize> = Vec::new();
    // Ties go to the value more notes hold, then by name and key.
    let by_name = by_size(facts, |value| counts[value]);
    while chosen.len() < GROUP_LIMIT {
        let Some(best) = (0..facts.values.len())
            .filter(|value| remaining[*value] > 0)
            .min_by(|left, right| {
                remaining[*right]
                    .cmp(&remaining[*left])
                    .then_with(|| by_name(left, right))
            })
        else {
            break;
        };
        let group = index(chosen.len());
        chosen.push(best);
        for holder in &holders[best] {
            let holder = *holder as usize;
            if placed[holder].is_some() {
                continue;
            }
            placed[holder] = Some(group);
            for value in &facts.notes[holder].values {
                let value = *value as usize;
                if splits[value] && remaining[value] > 0 {
                    remaining[value] -= 1;
                }
            }
        }
    }
    (chosen, placed)
}

/// The wedges in order, then Other and None when they hold notes, and the
/// group each note is drawn in.
fn groups_of(
    facts: &MapFacts,
    counts: &[usize],
    splits: &[bool],
    chosen: &[usize],
    placed: &[Option<u32>],
) -> (Vec<MapGroup>, Vec<u32>) {
    let mut groups: Vec<MapGroup> = chosen
        .iter()
        .map(|value| MapGroup {
            role: MapGroupRole::Value,
            key: facts.values[*value].key.clone(),
            name: facts.values[*value].name.clone(),
            count: 0,
            holding: counts[*value],
            share: 0.0,
        })
        .collect();
    let rest = |note: &NoteFact| note.values.iter().any(|value| splits[*value as usize]);
    let mut others = 0;
    let mut bare = 0;
    for (at, note) in facts.notes.iter().enumerate() {
        match placed[at] {
            Some(group) => groups[group as usize].count += 1,
            None if rest(note) => others += 1,
            None => bare += 1,
        }
    }
    let mut extra = |role: MapGroupRole, name: &str, count: usize| {
        (count > 0).then(|| {
            groups.push(MapGroup {
                role,
                key: String::new(),
                name: name.into(),
                count,
                holding: count,
                share: 0.0,
            });
            index(groups.len() - 1)
        })
    };
    let other_group = extra(MapGroupRole::Other, "Other", others);
    let none_group = extra(MapGroupRole::None, "None", bare);
    let total = facts.notes.len();
    for group in &mut groups {
        group.share = share(group.count, total);
    }
    let of_note = facts
        .notes
        .iter()
        .zip(placed)
        .map(|(note, placed)| {
            placed
                .or_else(|| if rest(note) { other_group } else { none_group })
                .unwrap_or(0)
        })
        .collect();
    (groups, of_note)
}

/// A notes map: wedges chosen largest first, each note in the largest wedge
/// it can join, notes ranked by how many others they are joined to.
pub(crate) fn notes_map(facts: &MapFacts, edges: MapEdges, limit: usize) -> MapResult {
    let total = facts.notes.len();
    let counts = holding(facts);
    let splits = splitting(&counts, total);
    let (chosen, placed) = choose_groups(facts, &counts, &splits);
    let (groups, group_of) = groups_of(facts, &counts, &splits, &chosen, &placed);
    // Rank by degree, then title and ID as the store ordered them.
    let pairs = neighbour_pairs(facts);
    let mut degree = vec![0u32; total];
    for (a, b) in &pairs {
        degree[*a as usize] += 1;
        degree[*b as usize] += 1;
    }
    let mut ranked: Vec<usize> = (0..total).collect();
    ranked.sort_by(|left, right| degree[*right].cmp(&degree[*left]).then(left.cmp(right)));
    let kept = ranked.len().min(limit.min(NOTE_LIMIT));
    let mut rank = vec![u32::MAX; total];
    for (place, at) in ranked.iter().enumerate() {
        rank[*at] = index(place);
    }
    let notes = ranked[..kept]
        .iter()
        .map(|at| MapNote {
            id: facts.notes[*at].id.clone(),
            title: facts.notes[*at].title.clone(),
            group: group_of[*at],
            rank: rank[*at],
            degree: degree[*at],
            matches: facts.notes[*at].matches,
        })
        .collect();
    // Edges between kept notes, those of the best-ranked notes first.
    let mut kept_edges: Vec<(u32, u32)> = if edges == MapEdges::None {
        Vec::new()
    } else {
        pairs
            .iter()
            .map(|(a, b)| {
                let (a, b) = (rank[*a as usize], rank[*b as usize]);
                (a.min(b), a.max(b))
            })
            .filter(|(_, high)| (*high as usize) < kept)
            .collect()
    };
    kept_edges.sort_unstable();
    let edges_truncated = kept_edges.len() > EDGE_LIMIT;
    kept_edges.truncate(EDGE_LIMIT);
    MapResult::Notes {
        groups,
        notes,
        edges: kept_edges
            .into_iter()
            .map(|(source, target)| MapEdge { source, target })
            .collect(),
        total,
        truncated: total > kept,
        edges_truncated,
    }
}

/// A facet map: the most used values, linked where notes use two together
/// often enough, counted by sorting each note's pairs as tag tidying does.
pub(crate) fn facets_map(facts: &MapFacts) -> MapResult {
    let total = facts.notes.len();
    let counts = holding(facts);
    let splits = splitting(&counts, total);
    let mut order: Vec<usize> = (0..facts.values.len())
        .filter(|value| splits[*value])
        .collect();
    order.sort_by(by_size(facts, |value| counts[value]));
    order.truncate(FACET_LIMIT);
    let mut place = vec![u32::MAX; facts.values.len()];
    for (at, value) in order.iter().enumerate() {
        place[*value] = index(at);
    }
    let mut pairs: Vec<u64> = Vec::new();
    let mut held: Vec<u32> = Vec::new();
    for note in &facts.notes {
        held.clear();
        held.extend(
            note.values
                .iter()
                .map(|value| place[*value as usize])
                .filter(|at| *at != u32::MAX),
        );
        held.sort_unstable();
        held.dedup();
        for (at, a) in held.iter().enumerate() {
            for b in &held[at + 1..] {
                pairs.push(u64::from(*a) << 32 | u64::from(*b));
            }
        }
    }
    pairs.sort_unstable();
    let size = |facet: u32| counts[order[facet as usize]];
    let mut links: Vec<MapLink> = pairs
        .chunk_by(|left, right| left == right)
        .filter_map(|run| {
            let (a, b) = ((run[0] >> 32) as u32, (run[0] & 0xffff_ffff) as u32);
            let together = run.len();
            let smaller = size(a).min(size(b));
            (together >= LINK_MIN_TOGETHER
                && together * LINK_MIN_SHARE.1 >= smaller * LINK_MIN_SHARE.0)
                .then_some(MapLink { a, b, together })
        })
        .collect();
    links.sort_by(|left, right| {
        right
            .together
            .cmp(&left.together)
            .then(left.a.cmp(&right.a))
            .then(left.b.cmp(&right.b))
    });
    links.truncate(LINK_LIMIT);
    MapResult::Facets {
        facets: order
            .iter()
            .map(|value| MapFacet {
                key: facts.values[*value].key.clone(),
                name: facts.values[*value].name.clone(),
                count: counts[*value],
            })
            .collect(),
        links,
        total,
    }
}

/// Values found more than once per note count once.
pub(crate) fn dedup_values(facts: &mut MapFacts) {
    for note in &mut facts.notes {
        note.values.sort_unstable();
        note.values.dedup();
    }
}

#[cfg(test)]
mod tests;
