// SPDX-License-Identifier: MPL-2.0
// Copyright (c) 2023–2026 BluInk

//! Derived document facts and relationships, published inside the canonical write.

pub(crate) mod document;
pub(crate) mod passages;

use std::collections::{BTreeSet, HashMap};

use rusqlite::{Transaction, params};
use serde_json::Value;

use crate::domain::merge::decisions::{self, Proposal};
use crate::domain::project::named_items;
use crate::store::projections::document::{SearchDocument, project_item};

use super::{Error, Result, item};

pub(crate) struct Prepared {
    pub(crate) document: SearchDocument,
    words: i64,
    decision: Option<decisions::Record>,
    publication_targets: BTreeSet<String>,
    snippet_search: Option<String>,
}

impl Prepared {
    /// The canonical ingress validator has already checked this envelope.
    pub(crate) fn new(value: &Value) -> Result<Self> {
        let id = value["id"]
            .as_str()
            .ok_or_else(|| Error::Invalid("Item has no ID.".to_owned()))?;
        let document = project_item(value, id).map_err(Error::Invalid)?;
        let words = value["analytics"]["current"]["wordCount"]
            .as_i64()
            .filter(|words| *words >= 0)
            .ok_or_else(|| Error::Invalid("Item has no valid word count.".to_owned()))?;
        let decision = (document.item_type == "conflict")
            .then(|| decisions::read(value).map_err(Error::Invalid))
            .transpose()?;
        let snippet_search = document.snippet.as_ref().map(snippet_search_text);
        Ok(Self {
            snippet_search,
            document,
            words,
            decision,
            publication_targets: crate::domain::project::candidate::publication_targets(value),
        })
    }

    pub(crate) fn install(&self, transaction: &Transaction<'_>, id: i64) -> Result<()> {
        self.install_with_references(transaction, id, None)
    }

    pub(super) fn install_with_references(
        &self,
        transaction: &Transaction<'_>,
        id: i64,
        references: Option<&HashMap<String, i64>>,
    ) -> Result<()> {
        let document = &self.document;
        transaction.prepare_cached(
            "INSERT INTO item_projection(item_id,preview,preview_image,analyzed_text_hash,word_count,export_facts_json,page_links_json,snippet_search_text)
             VALUES (?1,?2,?3,'',?4,?5,?6,?7) ON CONFLICT(item_id) DO UPDATE SET preview=excluded.preview,
             preview_image=excluded.preview_image,
             word_count=excluded.word_count,export_facts_json=excluded.export_facts_json,page_links_json=excluded.page_links_json,
             snippet_search_text=excluded.snippet_search_text",
        )?.execute(
            params![id,document.preview,document.preview_image,self.words,document.export_facts,serde_json::to_string(&document.page_links)?,self.snippet_search],
        )?;
        relationships(transaction, id, document, references)?;
        transaction
            .prepare_cached(
                "DELETE FROM relation WHERE source_id=?1 AND kind='publication_member'",
            )?
            .execute([id])?;
        for target in &self.publication_targets {
            edge(
                transaction,
                id,
                "publication_member",
                item::identity(transaction, target, None)?,
            )?;
        }
        passages(transaction, id, document)?;
        task(transaction, id, document)?;
        if let Some(record) = &self.decision {
            decision(transaction, id, record)?;
        }
        Ok(())
    }
}

fn relationships(
    transaction: &Transaction<'_>,
    id: i64,
    document: &SearchDocument,
    references: Option<&HashMap<String, i64>>,
) -> Result<()> {
    transaction.prepare_cached(
        "DELETE FROM relation WHERE source_id=?1 AND kind IN ('label','reference','snippet_citation','snippet_embed','task_owner','dashboard_folder')",
    )?.execute([id])?;
    let mut insert = transaction.prepare_cached(
        "INSERT INTO relation(source_id,kind,target_id) VALUES (?1,?2,?3) ON CONFLICT DO NOTHING",
    )?;
    for (kind, values, named) in [
        ("label", &document.labels, Some("label")),
        ("reference", &document.reference_targets, None),
        (
            "snippet_citation",
            &document.snippet_citation_targets,
            Some("snippet"),
        ),
        (
            "snippet_embed",
            &document.snippet_embed_targets,
            Some("snippet"),
        ),
    ] {
        for value in values {
            let target = if let Some(named) = named {
                item::identity(
                    transaction,
                    &named_items::id(named, value),
                    Some((named, value)),
                )?
            } else if let Some(&target) = references.and_then(|ids| ids.get(value)) {
                target
            } else {
                item::identity(transaction, value, None)?
            };
            insert.execute(params![id, kind, target])?;
        }
    }
    if let Some(task) = &document.task {
        let target = item::identity(transaction, &task.note_id, None)?;
        insert.execute(params![id, "task_owner", target])?;
    }
    if let Some(folder) = &document.folder {
        let target = item::identity(transaction, folder, None)?;
        insert.execute(params![id, "dashboard_folder", target])?;
    }
    Ok(())
}

fn edge(transaction: &Transaction<'_>, source: i64, kind: &str, target: i64) -> Result<()> {
    transaction
        .prepare_cached("INSERT INTO relation(source_id,kind,target_id) VALUES (?1,?2,?3) ON CONFLICT DO NOTHING")?
        .execute(params![source, kind, target])?;
    Ok(())
}

fn passages(transaction: &Transaction<'_>, id: i64, document: &SearchDocument) -> Result<()> {
    transaction.execute("DELETE FROM passage WHERE item_id=?1", [id])?;
    for (position, passage) in document.passages.iter().enumerate() {
        write_passage(transaction, id, position, passage)?;
    }
    Ok(())
}

fn task(transaction: &Transaction<'_>, id: i64, document: &SearchDocument) -> Result<()> {
    transaction.execute("DELETE FROM task_projection WHERE item_id=?1", [id])?;
    if let Some(task) = &document.task {
        let note_id = item::identity(transaction, &task.note_id, None)?;
        let completed = task
            .completed_at
            .as_deref()
            .map(parse_instant)
            .transpose()?;
        let due = task
            .due_date
            .as_deref()
            .map(|date| {
                jiff::civil::Date::strptime("%Y-%m-%d", date)
                    .map(crate::time::epoch_days)
                    .map_err(|error| Error::Invalid(error.to_string()))
            })
            .transpose()?;
        transaction.execute("INSERT INTO task_projection(item_id,note_id,text,completed_ms,due_day) VALUES (?1,?2,?3,?4,?5)",params![id,note_id,task.text,completed,due])?;
    }
    Ok(())
}

fn decision(transaction: &Transaction<'_>, id: i64, record: &decisions::Record) -> Result<()> {
    transaction.execute(
        "DELETE FROM relation WHERE source_id=?1 AND kind='decision_target'",
        [id],
    )?;
    transaction.execute("DELETE FROM open_decision WHERE item_id=?1", [id])?;
    if record.resolution.is_some() {
        return Ok(());
    }
    transaction.execute("INSERT INTO open_decision(item_id) VALUES (?1)", [id])?;
    let mut targets = BTreeSet::from([record.proposal.target()]);
    if let Proposal::Group(group) = &record.proposal {
        targets.extend(
            group
                .provisional
                .iter()
                .map(|field| field.field.item.as_str()),
        );
    }
    for target in targets {
        if crate::domain::project::identity::is_item_id(target) {
            edge(
                transaction,
                id,
                "decision_target",
                item::identity(transaction, target, None)?,
            )?;
        }
    }
    Ok(())
}

fn parse_instant(value: &str) -> Result<i64> {
    crate::time::parse_instant_millis(value).map_err(Error::Invalid)
}

pub(super) fn write_passage(
    transaction: &Transaction<'_>,
    id: i64,
    position: usize,
    passage: &crate::records::PassageRecord,
) -> Result<()> {
    transaction.execute(
            "INSERT INTO passage(item_id,block_id,position,text,fragment_json,truncated) VALUES (?1,?2,?3,?4,?5,?6)",
            params![id,passage.block_id,i64::try_from(position).map_err(|error|Error::Invalid(error.to_string()))?,passage.text,serde_json::to_string(&passage.fragment)?,passage.truncated],
        )?;
    for key in &passage.labels {
        let target = item::identity(
            transaction,
            &named_items::id("label", key),
            Some(("label", key)),
        )?;
        transaction.execute(
            "INSERT INTO passage_label(item_id,block_id,label_id) VALUES (?1,?2,?3)",
            params![id, passage.block_id, target],
        )?;
    }

    Ok(())
}

fn snippet_search_text(record: &Value) -> String {
    record["paragraph"]["content"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|node| node["text"].as_str())
        .collect::<String>()
        .to_lowercase()
        .replace('\n', " ")
}
