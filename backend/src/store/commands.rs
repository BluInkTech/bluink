// SPDX-License-Identifier: MPL-2.0
// Copyright (c) 2023–2026 BluInk

//! Ordinary authoring prepares content outside the writer and rechecks its base.
use super::{Error, Result, Store, item, mutations, project};
use rusqlite::Transaction;
use serde_json::{Map, Value};

pub(crate) fn archive_named(store: &Store, kind: &str, key: &str) -> Result<()> {
    let id = crate::domain::project::named_items::id(kind, key);
    let previous = store
        .read(|tx| item::read_header(tx, &id))?
        .filter(|header| header.value["meta"]["state"] == "active")
        .ok_or(Error::NotFound)?;
    let revision = previous.value["revision"]
        .as_str()
        .ok_or_else(|| Error::corrupt("Declaration has no revision."))?;
    metadata(
        store,
        &id,
        Some(revision),
        Map::from_iter([("state".into(), serde_json::json!("archived"))]),
        false,
    )?;
    Ok(())
}

use crate::domain::project::{config, identity::ItemId};

/// Create or replace an item. A new note or template may name its first tags
/// in `tags`, written as edges in the same write; a replacement never changes
/// tags (see `edges::set_item_tags`). Returns the item with its tags.
pub(crate) fn write(
    store: &Store,
    mut input: Value,
    expected: Option<&str>,
    activity_day: &str,
) -> Result<Value> {
    let tags = input
        .as_object_mut()
        .and_then(|fields| fields.remove("tags"))
        .filter(|tags| !tags.is_null())
        .map(|tags| {
            if expected.is_some() {
                return Err(Error::Invalid(
                    "Change an item's tags with set_item_tags.".to_owned(),
                ));
            }
            super::edges::normalize(serde_json::from_value(tags)?)
        })
        .transpose()?
        .filter(|tags| !tags.is_empty());
    let id = input["id"].as_str();
    if let Some(id) = id {
        ItemId::try_from(id).map_err(Error::Invalid)?;
    }
    let (previous, config) = store.read(|tx| {
        Ok((
            id.map(|id| item::read(tx, id, true)).transpose()?.flatten(),
            project::read_config(tx)?,
        ))
    })?;
    if previous
        .as_ref()
        .and_then(|value| value["revision"].as_str())
        != expected
    {
        return Err(Error::RevisionConflict);
    }
    let timezone = config["analytics"]["timezone"]
        .as_str()
        .ok_or_else(|| Error::Invalid("Project has no timezone.".to_owned()))?;
    let next = assemble_owned(input, previous.as_ref(), timezone).map_err(Error::Invalid)?;
    validate_content(previous.as_ref(), &next)?;
    let prepared = mutations::PreparedChange::new(next.clone(), expected.map(str::to_owned))?;
    let activity_day = activity_day.to_owned();
    store.write(move |tx| {
        validate_state(tx, previous.as_ref(), &next)?;
        let generation = mutations::apply(tx, &[prepared], &[], Some(&activity_day))?;
        if let Some(tags) = &tags {
            write_new_tags(tx, &next, tags, generation)?;
        }
        super::edges::with_tags(tx, next)
    })
}

/// The first tags of an item just written in this transaction.
pub(crate) fn write_new_tags(
    tx: &Transaction<'_>,
    item: &Value,
    tags: &[String],
    generation: i64,
) -> Result<()> {
    if !matches!(item["meta"]["type"].as_str(), Some("page" | "template")) {
        return Err(Error::Invalid(
            "Only notes and templates have tags.".to_owned(),
        ));
    }
    let id = item["id"]
        .as_str()
        .ok_or_else(|| Error::Invalid("Item has no ID.".to_owned()))?;
    let header = item::read_header(tx, id)?.ok_or(Error::NotFound)?;
    if super::edges::replace_tags(tx, header.id, id, tags)? {
        super::edges::mark_dirty(tx, id, generation)?;
    }
    Ok(())
}

pub(crate) fn metadata(
    store: &Store,
    id: &str,
    expected: Option<&str>,
    patch: Map<String, Value>,
    with_content: bool,
) -> Result<Value> {
    ItemId::try_from(id).map_err(Error::Invalid)?;
    let id = id.to_owned();
    let expected = expected.map(str::to_owned);
    store.write(move |tx| {
        // One header and membership read serves validation, the edit and the response.
        let header = item::read_header(tx, &id)?.ok_or(Error::NotFound)?;
        if expected
            .as_ref()
            .is_some_and(|revision| header.value["revision"].as_str() != Some(revision.as_str()))
        {
            return Err(Error::RevisionConflict);
        }
        let needs_content = matches!(
            header.value["meta"]["type"].as_str(),
            Some("goal" | "property" | "snippet" | "tag" | "smart_folder" | "dashboard")
        );
        let previous = item::assemble(tx, header.value.clone(), header.id, needs_content)?;
        let mut next = previous.clone();
        next["meta"]
            .as_object_mut()
            .ok_or_else(|| Error::Invalid("Item has no metadata.".to_owned()))?
            .extend(patch.clone());
        // A true no-op keeps its revision and produces no history work.
        if next["meta"] == previous["meta"] {
            let value = if with_content == needs_content {
                previous
            } else {
                item::assemble(tx, header.value, header.id, with_content)?
            };
            return super::edges::with_tags(tx, value);
        }
        validate_content(Some(&previous), &next)?;
        validate_state(tx, Some(&previous), &next)?;
        // Archiving a tag needs it unused; restoring one needs its name free.
        if next["meta"]["type"] == "tag" {
            mutations::check_removed_declaration(tx, &next)?;
            validate_tag_name(tx, Some(&previous), &next)?;
        }
        let revision = header.value["revision"]
            .as_str()
            .ok_or_else(|| Error::Invalid("Item has no revision.".to_owned()))?
            .to_owned();
        let edited = mutations::metadata_from(tx, &id, &header, &revision, &patch)?;
        let value = item::assemble(tx, edited.value, edited.id, with_content)?;
        super::edges::with_tags(tx, value)
    })
}

pub(crate) fn validate_content(previous: Option<&Value>, next: &Value) -> Result<()> {
    let kind = next["meta"]["type"].as_str();
    if kind == Some("conflict") || previous.is_some_and(|value| value["meta"]["type"] == "conflict")
    {
        return Err(Error::Invalid(
            "Decisions are managed by the merge coordinator.".to_owned(),
        ));
    }
    // Only renaming changes a tag's name, and its title follows it.
    if kind == Some("tag") && next.get("content").is_some() {
        crate::domain::project::tags::validate_record(next, next["id"].as_str().unwrap_or(""))
            .map_err(Error::Invalid)?;
    }
    if matches!(kind, Some("page" | "template")) && next.get("content").is_some() {
        crate::domain::document::links::validate_http_links(
            crate::domain::document::document_root(&next["content"]),
            None,
        )
        .map_err(Error::Invalid)?;
    }
    validate_folder_change(previous, next)?;
    if let Some(previous) = previous {
        if kind == Some("goal") && previous["content"] != next["content"] {
            return Err(Error::Invalid(
                "Writing goal dates and targets cannot change. End this goal and create another."
                    .to_owned(),
            ));
        }
        // An archived snippet changes only as it comes back, under a new snippet of its key.
        if kind == Some("snippet")
            && previous["meta"]["state"] == "archived"
            && next["meta"]["state"] != "active"
        {
            return Err(Error::Invalid(format!(
                "Snippet {} is archived.",
                next["content"]["key"].as_str().unwrap_or_default()
            )));
        }
        if kind == Some("property") && previous["meta"]["state"] == "active" {
            if previous["content"]["valueType"] != next["content"]["valueType"] {
                return Err(Error::Invalid(
                    "A property's value type cannot change.".to_owned(),
                ));
            }
            for option in previous["content"]["options"]
                .as_array()
                .into_iter()
                .flatten()
            {
                if !next["content"]["options"]
                    .as_array()
                    .is_some_and(|options| options.contains(option))
                {
                    return Err(Error::Invalid(
                        "Existing property options cannot be removed.".to_owned(),
                    ));
                }
            }
        }
    }
    if kind == Some("property")
        && next["meta"]["state"] != "active"
        && next["content"]["key"]
            .as_str()
            .is_some_and(config::is_required_builtin_property)
    {
        return Err(Error::Invalid(
            "Required built-in properties cannot be archived.".to_owned(),
        ));
    }
    Ok(())
}

pub(crate) fn validate_state(
    tx: &Transaction<'_>,
    previous: Option<&Value>,
    next: &Value,
) -> Result<()> {
    if next["meta"]["type"] == "dashboard" {
        validate_dashboard_folder(tx, next)?;
        validate_new_widget_targets(tx, previous, next)?;
    }
    if next["meta"]["type"] == "smart_folder" {
        validate_folder_default(tx, previous, next)?;
    }
    if matches!(
        next["meta"]["type"].as_str(),
        Some("smart_folder" | "dashboard")
    ) {
        validate_place(tx, previous, next)?;
    }
    if next["meta"]["type"] == "goal"
        && next["meta"]["state"] == "active"
        && !previous.is_some_and(|value| value["meta"]["state"] == "active")
    {
        validate_goal(tx, next)?;
    }
    Ok(())
}

/// Active tag names are unique regardless of case. Merged-in duplicates may
/// coexist; only a local write that names or restores a tag is checked.
pub(crate) fn validate_tag_name(
    tx: &Transaction<'_>,
    previous: Option<&Value>,
    next: &Value,
) -> Result<()> {
    if next["meta"]["type"] != "tag" || next["meta"]["state"] != "active" {
        return Ok(());
    }
    // A tag's title is always its name, and headers carry it without content.
    let name = next["meta"]["title"].as_str().unwrap_or_default();
    if previous.is_some_and(|value| {
        value["meta"]["state"] == "active" && value["meta"]["title"].as_str() == Some(name)
    }) {
        return Ok(());
    }
    let key = crate::domain::project::tags::name_key(name);
    let mut others = tx.prepare_cached(
        "SELECT title FROM item INDEXED BY item_tag_names WHERE type='tag' AND state='active' AND uuid<>?1",
    )?;
    let mut rows = others.query([next["id"].as_str()])?;
    while let Some(row) = rows.next()? {
        if crate::domain::project::tags::name_key(&row.get::<_, String>(0)?) == key {
            return Err(Error::Invalid(format!(
                "A tag named {name} already exists."
            )));
        }
    }
    Ok(())
}

/// Local rules for smart folders that need only the record before and after:
/// a folder is made with `create_smart_folder`, and All notes keeps its name,
/// its rules and its place in the project.
fn validate_folder_change(previous: Option<&Value>, next: &Value) -> Result<()> {
    let invalid = |message: &str| Err(Error::Invalid(message.to_owned()));
    if next["meta"]["type"] != "smart_folder" {
        return Ok(());
    }
    let Some(previous) = previous else {
        return invalid("Create smart folders with create_smart_folder.");
    };
    let builtin = |value: &Value| value["content"].get("builtin").cloned();
    if next.get("content").is_some() && builtin(previous) != builtin(next) {
        return invalid("All notes is built in.");
    }
    if builtin(previous).is_some() {
        if next["meta"]["title"] != previous["meta"]["title"] {
            return invalid("All notes cannot be renamed.");
        }
        if next["meta"]["state"] != "active" {
            return invalid("All notes cannot be archived.");
        }
        if next.get("content").is_some() && next["content"]["query"] != previous["content"]["query"]
        {
            return invalid("All notes has no rules to change.");
        }
    }
    Ok(())
}

/// A folder that names a new default names an active dashboard inside it.
/// The reference is soft: one archived or moved away later stays, and the
/// folder's first dashboard is its default meanwhile, so a folder naming it
/// can still be saved.
fn validate_folder_default(
    tx: &Transaction<'_>,
    previous: Option<&Value>,
    next: &Value,
) -> Result<()> {
    let Some(id) = next
        .get("content")
        .and_then(|content| content.get("defaultDashboardId"))
        .and_then(Value::as_str)
    else {
        return Ok(());
    };
    if previous.is_some_and(|value| value["content"]["defaultDashboardId"].as_str() == Some(id)) {
        return Ok(());
    }
    let inside: bool = tx.query_row(
        "SELECT EXISTS(SELECT 1 FROM item i JOIN item_body b ON b.item_id=i.id
         WHERE i.uuid=?1 AND i.type='dashboard' AND i.state='active'
         AND json_extract(b.content_json,'$.folderId')=?2)",
        [id, next["id"].as_str().unwrap_or_default()],
        |row| row.get(0),
    )?;
    if inside {
        Ok(())
    } else {
        Err(Error::Invalid(
            "A folder opens on an active dashboard inside it.".to_owned(),
        ))
    }
}

/// An active dashboard is inside an active smart folder. Archiving a folder
/// archives its dashboards, so this holds for every active dashboard.
/// A folder's or a dashboard's place is its own among its siblings. A place
/// is worked out from a snapshot before the writer, so one that another write
/// took meanwhile is a conflict, which `placing` works out again.
fn validate_place(tx: &Transaction<'_>, previous: Option<&Value>, next: &Value) -> Result<()> {
    if next["meta"]["state"] != "active" {
        return Ok(());
    }
    let Some(content) = next.get("content") else {
        return Ok(());
    };
    let Some(position) = content["position"].as_str() else {
        return Ok(());
    };
    let folder = content["folderId"].as_str();
    // Only a new place is checked: an edit that keeps its place keeps it.
    if previous.is_some_and(|previous| {
        previous["content"]["position"].as_str() == Some(position)
            && previous["content"]["folderId"].as_str() == folder
    }) {
        return Ok(());
    }
    let taken: bool = tx.query_row(
        "SELECT EXISTS(SELECT 1 FROM item i JOIN item_body b ON b.item_id=i.id
          WHERE i.type=?1 AND i.state='active' AND i.uuid<>?2
            AND json_extract(b.content_json,'$.position')=?3
            AND (?4 IS NULL OR json_extract(b.content_json,'$.folderId')=?4))",
        rusqlite::params![
            next["meta"]["type"].as_str(),
            next["id"].as_str(),
            position,
            folder
        ],
        |row| row.get(0),
    )?;
    if taken {
        return Err(Error::RevisionConflict);
    }
    Ok(())
}

fn validate_dashboard_folder(tx: &Transaction<'_>, next: &Value) -> Result<()> {
    if next["meta"]["state"] != "active" {
        return Ok(());
    }
    let Some(content) = next.get("content") else {
        return Ok(());
    };
    let folder = content["folderId"].as_str().unwrap_or_default();
    let active: bool = tx.query_row(
        "SELECT EXISTS(SELECT 1 FROM item WHERE uuid=?1 AND type='smart_folder' AND state='active')",
        [folder],
        |row| row.get(0),
    )?;
    if active {
        Ok(())
    } else {
        Err(Error::Invalid(
            "A dashboard must be inside an active smart folder.".to_owned(),
        ))
    }
}

/// A dashboard may draw a widget only on an active smart folder, and point a
/// link only at an active smart folder, note or dashboard. Targets
/// archived or removed later stay, shown as missing where used, and a
/// dashboard naming them can still be saved.
pub(crate) fn validate_new_widget_targets(
    tx: &Transaction<'_>,
    previous: Option<&Value>,
    next: &Value,
) -> Result<()> {
    use crate::domain::project::{dashboards, widgets};
    let Some(content) = next.get("content") else {
        return Ok(());
    };
    let dashboard = dashboards::read_dashboard(content).map_err(Error::Invalid)?;
    let before: Option<dashboards::DashboardContent> =
        previous.and_then(|value| dashboards::read_dashboard(&value["content"]).ok());
    let known = before
        .as_ref()
        .map(|dashboard| widgets::references(&dashboard.widgets))
        .unwrap_or_default();
    for (kind, id) in widgets::references(&dashboard.widgets) {
        if known.contains(&(kind, id)) {
            continue;
        }
        let active: bool = tx.query_row(
            "SELECT EXISTS(SELECT 1 FROM item WHERE uuid=?1 AND type=?2 AND state='active')",
            [id, kind],
            |row| row.get(0),
        )?;
        if !active {
            let message = match kind {
                "smart_folder" => "A widget can name only an active smart folder.",
                "dashboard" => "A link can open only an active dashboard.",
                _ => "A link can open only an active note.",
            };
            return Err(Error::Invalid(message.to_owned()));
        }
    }
    Ok(())
}

fn validate_goal(tx: &Transaction<'_>, next: &Value) -> Result<()> {
    let content = &next["content"];
    if content["scope"] == "folder" {
        let id = content["folderId"]
            .as_str()
            .ok_or_else(|| Error::Invalid("Choose a smart folder.".to_owned()))?;
        let folder = item::read(tx, id, true)?.ok_or(Error::NotFound)?;
        if folder["meta"]["type"] != "smart_folder"
            || folder["meta"]["state"] != "active"
            || folder["content"]["query"] != content["query"]
        {
            return Err(Error::Invalid(
                "Writing goals need an active smart folder with the captured query.".to_owned(),
            ));
        }
    }
    let overlap: bool = tx.query_row(
        "SELECT EXISTS(SELECT 1 FROM item i JOIN item_body b ON b.item_id=i.id
        WHERE i.type='goal' AND i.state='active' AND i.uuid!=?1
        AND json_extract(b.content_json,'$.scope')=?2
        AND (?2!='folder' OR json_extract(b.content_json,'$.folderId')=?3)
        AND json_extract(b.content_json,'$.startDate')<=?4
        AND json_extract(b.content_json,'$.endDate')>=?5)",
        rusqlite::params![
            next["id"].as_str(),
            content["scope"].as_str(),
            content["folderId"].as_str(),
            content["endDate"].as_str(),
            content["startDate"].as_str()
        ],
        |row| row.get(0),
    )?;
    if overlap {
        return Err(Error::Invalid(
            "This scope already has a writing goal for those dates.".to_owned(),
        ));
    }
    Ok(())
}

/// Capture effects once, then supply them explicitly to authoring calculations.
pub(crate) fn with_authoring_values<T, E>(
    prepare: impl FnOnce(
        &mut crate::domain::project::assemble::AuthoringValues<'_>,
    ) -> std::result::Result<T, E>,
) -> std::result::Result<T, E> {
    let timestamp = crate::time::format_millis(jiff::Timestamp::now());
    let mut ids = std::iter::repeat_with(|| uuid::Uuid::now_v7().to_string());
    prepare(&mut crate::domain::project::assemble::AuthoringValues {
        timestamp: &timestamp,
        ids: &mut ids,
    })
}

pub(crate) fn assemble_item(
    input: &Value,
    existing: Option<&Value>,
    timezone: &str,
) -> std::result::Result<Value, String> {
    assemble_owned(input.clone(), existing, timezone)
}

pub(crate) fn assemble_owned(
    input: Value,
    existing: Option<&Value>,
    timezone: &str,
) -> std::result::Result<Value, String> {
    with_authoring_values(|values| {
        crate::domain::project::assemble::assemble_owned_item(input, existing, timezone, values)
    })
}

/// Validate and commit a keyed paragraph through the ordinary canonical writer.
pub(crate) fn write_snippet(
    store: &Store,
    key: &str,
    paragraph: Value,
    expected_revision: Option<&str>,
) -> Result<Value> {
    use crate::domain::project::snippets;
    let id = snippets::item_id(key).map_err(Error::Invalid)?;
    snippets::validate_reference_paragraph(&paragraph, true).map_err(Error::Invalid)?;
    // A new snippet may take an archived one's key: the key names its identity,
    // so that snippet comes back with the new text, its history kept.
    let existing = if expected_revision.is_none() {
        store.read(|tx| item::read_header(tx, &id))?
    } else {
        None
    };
    if existing
        .as_ref()
        .is_some_and(|header| header.value["meta"]["state"] != "archived")
    {
        return Err(Error::Invalid(format!("Snippet {key} already exists.")));
    }
    let revived = existing.and_then(|header| header.value["revision"].as_str().map(str::to_owned));
    let mut input =
        serde_json::json!({"id":id,"meta":{"type":"snippet","title":key},"content":{"key":key}});
    if revived.is_some() {
        input["meta"]["state"] = serde_json::json!("active");
    }
    input["content"]["paragraph"] = paragraph;
    let item = write(
        store,
        input,
        expected_revision.or(revived.as_deref()),
        &crate::time::utc_date(jiff::Timestamp::now()).to_string(),
    )?;
    snippets::record(&item).map_err(Error::corrupt)
}
