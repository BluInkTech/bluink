// SPDX-License-Identifier: MPL-2.0
// Copyright (c) 2023–2026 BluInk

//! Writing activity counted per accepted save, and the immutable `stats/`
//! records a checkpoint seals it into. A record holds what one device wrote
//! between two of its checkpoints, so the records in a checkpoint add up to the
//! same statistics on every device.

use super::{identity::ItemId, item::is_canonical_date};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeSet;

/// One save's contribution to a page's day.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Contribution {
    pub(crate) day: String,
    /// The page credited; a completed task credits its owning page.
    pub(crate) page_id: String,
    pub(crate) totals: Totals,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct Totals {
    pub(crate) words_added: i64,
    pub(crate) words_deleted: i64,
    pub(crate) editing_events: i64,
    pub(crate) tasks_completed: i64,
}

impl Totals {
    fn valid(&self) -> bool {
        let counts = [
            self.words_added,
            self.words_deleted,
            self.editing_events,
            self.tasks_completed,
        ];
        counts
            .iter()
            .all(|count| (0..=MAX_SAFE_INTEGER).contains(count))
            && counts.iter().any(|count| *count > 0)
    }
}

const MAX_SAFE_INTEGER: i64 = (1 << 53) - 1;

#[derive(Clone, Debug, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
#[cfg_attr(test, derive(ts_rs::TS))]
pub(crate) struct ItemActivity {
    pub(crate) words_added: i64,
    pub(crate) words_deleted: i64,
    pub(crate) net_word_change: i64,
    pub(crate) editing_events: u64,
    pub(crate) tasks_completed: u64,
}

#[derive(Clone, Debug, Serialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub(crate) struct ActivityDay {
    pub(crate) date: String,
    #[serde(flatten)]
    pub(crate) activity: ItemActivity,
    pub(crate) notes_touched: u64,
}

/// A page save whose analysed text changed is one editing event, crediting its
/// word-count change; a task's transition into completed counts once for its page.
pub(crate) fn contributions(
    existing: Option<&Value>,
    next: &Value,
    date: &str,
) -> Result<Vec<Contribution>, String> {
    if !is_canonical_date(date) {
        return Err("Activity date must be a canonical date.".to_owned());
    }
    let id = next["id"].as_str().ok_or("Item has no ID")?;
    let mut credited = Vec::new();
    if next["meta"]["type"] == "page"
        && existing.map(|item| &item["analytics"]["current"]["contentHash"])
            != Some(&next["analytics"]["current"]["contentHash"])
    {
        let previous_words = existing
            .and_then(|item| item["analytics"]["current"]["wordCount"].as_i64())
            .unwrap_or(0);
        let next_words = next["analytics"]["current"]["wordCount"]
            .as_i64()
            .ok_or("Item has no word count")?;
        let change = next_words - previous_words;
        credited.push(Contribution {
            day: date.to_owned(),
            page_id: id.to_owned(),
            totals: Totals {
                words_added: change.max(0),
                words_deleted: (-change).max(0),
                editing_events: 1,
                tasks_completed: 0,
            },
        });
    }
    if next["meta"]["type"] == "task"
        && next["content"].get("completedAt").is_some()
        && existing.is_none_or(|previous| previous["content"].get("completedAt").is_none())
    {
        credited.push(Contribution {
            day: date.to_owned(),
            page_id: next["content"]["noteId"]
                .as_str()
                .ok_or("Task has no owning note")?
                .to_owned(),
            totals: Totals {
                tasks_completed: 1,
                ..Totals::default()
            },
        });
    }
    Ok(credited)
}

/// `stats/<yyyy>/<mm>/<dd>/<id>.json`: the date a device sealed the record, in
/// UTC, and a fresh identity, so two devices never write the same path. Nested
/// folders keep each Git tree that a new record rewrites small.
pub(crate) fn is_stats_path(path: &str) -> bool {
    let parts: Vec<_> = path.split('/').collect();
    let ["stats", year, month, day, file] = parts.as_slice() else {
        return false;
    };
    let digits =
        |part: &str, length| part.len() == length && part.bytes().all(|b| b.is_ascii_digit());
    digits(year, 4)
        && digits(month, 2)
        && digits(day, 2)
        && is_canonical_date(&format!("{year}-{month}-{day}"))
        && file
            .strip_suffix(".json")
            .is_some_and(|id| ItemId::try_from(id).is_ok())
}

pub(crate) fn stats_path(sealed: jiff::Timestamp, id: &str) -> String {
    format!("stats/{}/{id}.json", sealed.strftime("%Y/%m/%d"))
}

/// One row of a stats record.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct StatsRow {
    pub(crate) day: String,
    pub(crate) page: String,
    #[serde(flatten)]
    pub(crate) totals: Totals,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct StatsRecord {
    activity: Vec<StatsRow>,
}

/// Rows sorted by day and page, each pair once, so a record has one encoding.
pub(crate) fn stats_record(rows: Vec<StatsRow>) -> Result<Value, String> {
    let value = serde_json::to_value(StatsRecord { activity: rows }).map_err(|e| e.to_string())?;
    parse_stats_record(&value)?;
    Ok(value)
}

pub(crate) fn parse_stats_record(value: &Value) -> Result<Vec<StatsRow>, String> {
    let record: StatsRecord = serde_json::from_value(value.clone())
        .map_err(|error| format!("Invalid statistics record: {error}"))?;
    if record.activity.is_empty() {
        return Err("A statistics record needs at least one row.".to_owned());
    }
    let mut seen = BTreeSet::new();
    let mut previous: Option<(&str, &str)> = None;
    for row in &record.activity {
        if !is_canonical_date(&row.day)
            || ItemId::try_from(row.page.as_str()).is_err()
            || !row.totals.valid()
        {
            return Err("A statistics row has an invalid day, page or count.".to_owned());
        }
        let key = (row.day.as_str(), row.page.as_str());
        if previous.is_some_and(|previous| previous >= key) || !seen.insert(key) {
            return Err("Statistics rows must be sorted by day and page, each once.".to_owned());
        }
        previous = Some(key);
    }
    Ok(record.activity)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    const PAGE: &str = "01a0e2a0-0000-7000-8000-000000000001";

    #[test]
    fn stats_paths_name_a_real_day_and_an_identity() {
        let id = "01a0e2a0-0000-7000-8000-000000000002";
        assert!(is_stats_path(&format!("stats/2026/11/09/{id}.json")));
        for path in [
            format!("stats/2026/02/30/{id}.json"),
            format!("stats/2026/1/09/{id}.json"),
            format!("stats/2026/11/09/{id}.txt"),
            "stats/2026/11/09/not-an-id.json".to_owned(),
            format!("stats/2026/11/{id}.json"),
        ] {
            assert!(!is_stats_path(&path), "{path}");
        }
        let sealed = "2026-11-09T23:30:00Z".parse().unwrap();
        assert_eq!(
            stats_path(sealed, id),
            format!("stats/2026/11/09/{id}.json")
        );
    }

    #[test]
    fn a_stats_record_has_one_encoding_and_only_counts() {
        let row = |day: &str, words| StatsRow {
            day: day.to_owned(),
            page: PAGE.to_owned(),
            totals: Totals {
                words_added: words,
                editing_events: 1,
                ..Totals::default()
            },
        };
        let value = stats_record(vec![row("2026-11-08", 5), row("2026-11-09", 0)]).unwrap();
        assert_eq!(
            value,
            json!({"activity":[
                {"day":"2026-11-08","page":PAGE,"wordsAdded":5,"wordsDeleted":0,"editingEvents":1,"tasksCompleted":0},
                {"day":"2026-11-09","page":PAGE,"wordsAdded":0,"wordsDeleted":0,"editingEvents":1,"tasksCompleted":0}
            ]})
        );
        assert!(stats_record(vec![row("2026-11-09", 1), row("2026-11-08", 1)]).is_err());
        assert!(stats_record(vec![row("2026-11-09", 1), row("2026-11-09", 2)]).is_err());
        assert!(stats_record(Vec::new()).is_err());
        let mut empty = row("2026-11-09", 0);
        empty.totals.editing_events = 0;
        assert!(stats_record(vec![empty]).is_err());
        let mut extra = value;
        extra["device"] = json!("Laptop");
        assert!(parse_stats_record(&extra).is_err());
    }

    #[test]
    fn a_completed_task_credits_its_page_once() {
        let task = |completed: bool| {
            let mut task = json!({"id":"01a0e2a0-0000-7000-8000-000000000003","meta":{"type":"task"},
                "content":{"noteId":PAGE,"text":"Revise"}});
            if completed {
                task["content"]["completedAt"] = json!("2026-11-09T10:00:00.000Z");
            }
            task
        };
        let credited = contributions(Some(&task(false)), &task(true), "2026-11-09").unwrap();
        assert_eq!(credited.len(), 1);
        assert_eq!(credited[0].page_id, PAGE);
        assert_eq!(credited[0].totals.tasks_completed, 1);
        assert_eq!(
            contributions(Some(&task(true)), &task(true), "2026-11-09").unwrap(),
            []
        );
    }
}
