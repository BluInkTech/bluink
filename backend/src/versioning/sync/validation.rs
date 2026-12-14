// SPDX-License-Identifier: MPL-2.0
// Copyright (c) 2023–2026 BluInk
use crate::{
    domain::publication::{self, theme},
    versioning::{Result, failure},
};
use git2::{Oid, Repository};
use serde_json::Value;
use std::collections::BTreeMap;

pub(super) fn config_at(repo: &Repository, commit: Oid) -> Result<Value> {
    use crate::domain::project::config;
    let entry = repo
        .find_commit(commit)?
        .tree()?
        .get_path(std::path::Path::new("bluink.json"))
        .map_err(|_| failure("The destination is not a Bluink project"))?;
    let blob = repo.find_blob(entry.id())?;
    config::parse_project_config(blob.content()).map_err(|message| {
        let header = serde_json::from_slice::<Value>(blob.content()).ok();
        if header.is_some_and(|v| {
            v["format"] == "bluink-project"
                && v["formatVersion"]
                    .as_u64()
                    .is_some_and(|n| n > config::PROJECT_FORMAT_VERSION)
        }) {
            failure("This project needs a newer Bluink version.").classified("needs_newer_bluink")
        } else {
            failure(message)
        }
    })
}

pub(crate) type Themes = BTreeMap<String, BTreeMap<String, Oid>>;

fn theme_files(files: &BTreeMap<String, Oid>) -> Result<Themes> {
    let mut themes = Themes::new();
    for (path, oid) in files {
        if let Some(rest) = path.strip_prefix("themes/") {
            let (id, file) = rest
                .split_once('/')
                .ok_or_else(|| failure("Invalid theme path"))?;
            themes
                .entry(id.into())
                .or_default()
                .insert(file.into(), *oid);
        }
    }
    Ok(themes)
}

fn theme_package(repo: &Repository, id: &str, entries: &BTreeMap<String, Oid>) -> Result<()> {
    let mut bytes = BTreeMap::new();
    let mut size = 0usize;
    for (name, oid) in entries {
        let blob = repo.find_blob(*oid)?;
        let content = blob.content();
        size = size
            .checked_add(content.len())
            .ok_or_else(|| failure("Theme size overflow"))?;
        if size > 16 * 1024 * 1024 || bytes.len() >= 256 {
            return Err(failure("Theme package exceeds its size or file limit"));
        }
        bytes.insert(name.clone(), content.to_vec());
    }
    theme::validate_package(id, &bytes)?;
    Ok(())
}

fn publication_theme(repo: &Repository, themes: &Themes, oid: Oid) -> Result<()> {
    publication_theme_of(
        themes,
        &serde_json::from_slice(repo.find_blob(oid)?.content())?,
    )
}

fn publication_theme_of(themes: &Themes, value: &Value) -> Result<()> {
    if value["meta"]["type"] != "publication" {
        return Ok(());
    }
    let publication: publication::PublicationContent =
        serde_json::from_value(value["content"].clone())?;
    if !themes.contains_key(&publication.theme_id) && !theme::is_builtin(&publication.theme_id) {
        return Err(failure(format!(
            "Publication {} references an unavailable theme",
            value["id"]
        )));
    }
    Ok(())
}

/// Checks every theme package and decision attachment of a complete tree and
/// returns its themes; each item then goes through `complete_item`, so a
/// caller that parses every item anyway checks it from that one parse.
pub(crate) fn complete_packages(
    repo: &Repository,
    files: &BTreeMap<String, Oid>,
) -> Result<Themes> {
    let themes = theme_files(files)?;
    for (id, entries) in &themes {
        theme_package(repo, id, entries)?;
    }
    decision_asset_paths(repo, files)?;
    Ok(themes)
}

/// The checks `complete_packages` leaves to each item: a publication's theme
/// exists and a decision's attachments are in the tree.
pub(crate) fn complete_item(
    files: &BTreeMap<String, Oid>,
    themes: &Themes,
    item: &Value,
) -> Result<()> {
    publication_theme_of(themes, item)?;
    item_decision_assets(files, item)
}

/// `base` passed `complete_packages`. Revalidate changed theme packages and changed
/// items; removing a theme rechecks every publication.
pub(crate) fn changed_packages(
    repo: &Repository,
    files: &BTreeMap<String, Oid>,
    base: &BTreeMap<String, Oid>,
) -> Result<()> {
    let themes = theme_files(files)?;
    let previous = theme_files(base)?;
    for (id, entries) in &themes {
        if previous.get(id) != Some(entries) {
            theme_package(repo, id, entries)?;
        }
    }
    let removed = previous.keys().any(|id| !themes.contains_key(id));
    for (path, oid) in files {
        if path.starts_with("items/") && (removed || base.get(path) != Some(oid)) {
            publication_theme(repo, &themes, *oid)?;
        }
    }
    Ok(())
}

/// Binary file Decisions use Git object IDs. Tree entries keep those bytes
/// reachable for transfers even when no current asset path uses them.
pub(super) fn decision_assets(
    proposal: &crate::domain::merge::decisions::Proposal,
) -> Result<Vec<Oid>> {
    use crate::domain::merge::model::Fragment;
    use crate::versioning::repository::{self, Kind};
    let Some(file) = proposal.file_decision() else {
        return Ok(Vec::new());
    };
    if repository::tracked(&file.path) != Some(Kind::Binary) {
        return Ok(Vec::new());
    }
    [
        &file.base,
        &file.alternatives[0].value,
        &file.alternatives[1].value,
    ]
    .into_iter()
    .filter_map(|fragment| match fragment {
        Fragment::Present(value) => Some(value),
        Fragment::Missing => None,
    })
    .map(|value| {
        Ok(Oid::from_str(
            value
                .as_str()
                .ok_or_else(|| failure("Invalid Decision attachment"))?,
        )?)
    })
    .collect()
}

pub(crate) fn check_decision_assets(
    repo: &Repository,
    files: &BTreeMap<String, Oid>,
    base: &BTreeMap<String, Oid>,
) -> Result<()> {
    let recheck = base
        .iter()
        .any(|(path, oid)| path.starts_with("decision-assets/") && files.get(path) != Some(oid));
    decision_asset_paths(repo, files)?;
    for (path, oid) in files {
        if path.starts_with("items/") && (recheck || base.get(path) != Some(oid)) {
            item_decision_assets(
                files,
                &serde_json::from_slice(repo.find_blob(*oid)?.content())?,
            )?;
        }
    }
    Ok(())
}

fn decision_asset_paths(repo: &Repository, files: &BTreeMap<String, Oid>) -> Result<()> {
    for (path, oid) in files {
        if let Some(name) = path.strip_prefix("decision-assets/") {
            if *oid != Oid::from_str(name)? {
                return Err(failure(
                    "Decision attachment path does not match its Git object",
                ));
            }
            repo.find_blob(*oid)?;
        }
    }
    Ok(())
}

fn item_decision_assets(files: &BTreeMap<String, Oid>, item: &Value) -> Result<()> {
    if item["meta"]["type"] == "conflict" {
        for asset in decision_assets(&crate::domain::merge::decisions::read(item)?.proposal)? {
            if files.get(&format!("decision-assets/{asset}")) != Some(&asset) {
                return Err(failure("Decision attachment is absent from the checkpoint"));
            }
        }
    }
    Ok(())
}
