// SPDX-License-Identifier: MPL-2.0
// Copyright (c) 2023–2026 BluInk

//! Setups: a way of working shared as a file, without notes beyond the few
//! pages its widgets need, such as an inbox. Rust creates a setup's missing
//! properties and tags, its templates, pages, its dashboard and, when the
//! setup needs a set of notes of its own, the smart folder the dashboard goes
//! inside as its default, together in one recoverable write; without a
//! folder, the dashboard goes inside All notes. A section may draw on every
//! note instead of the folder's with `"allNotes": true`. A setup names tags by name: each is the
//! active tag with that name in any case, or a new tag.
use super::{
    assemble::AuthoringValues,
    properties::{SetupDeclarations, SetupProperty},
};
use serde::Deserialize;
use serde_json::{Map, Value, json};
use std::collections::{BTreeMap, BTreeSet, HashMap};

const FORMAT: &str = "bluink.setup";
/// The most templates one setup may bring.
const MAX_TEMPLATES: usize = 24;
/// The most pages one setup may bring.
const MAX_PAGES: usize = 8;
/// Metadata a template value may not set: the envelope belongs to the template.
const ENVELOPE_KEYS: [&str; 4] = ["type", "state", "title", "propertyKeys"];

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct Setup {
    format: String,
    version: u8,
    name: String,
    summary: String,
    #[serde(default)]
    #[expect(
        dead_code,
        reason = "Shown by the gallery; the folder does not store it."
    )]
    description: Option<String>,
    properties: Vec<SetupProperty>,
    templates: Vec<SetupTemplate>,
    /// Pages the dashboard's widgets name by key, such as an inbox.
    #[serde(default)]
    pages: Vec<SetupTemplate>,
    /// The smart folder of a setup whose notes are a set of their own: its
    /// suggested title, appearance, rules, calendar field and template (by
    /// key). Its dashboard is its default. Sections that gather from every
    /// note, such as GTD's next actions, say `"allNotes": true`.
    #[serde(default)]
    folder: Option<super::folders::FolderSpec>,
    /// The dashboard, inside the folder or else All notes, titled as the
    /// setup's title unless it says otherwise. Its widgets name templates and
    /// pages by their keys.
    dashboard: super::dashboards::DashboardSpec,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct SetupTemplate {
    /// Names the template within the setup file only.
    key: String,
    title: String,
    #[serde(default)]
    values: Map<String, Value>,
    #[serde(default)]
    property_keys: Vec<String>,
    /// Tag names.
    #[serde(default)]
    tags: Vec<String>,
    document: Value,
}

fn invalid(message: impl Into<String>) -> String {
    message.into()
}

fn text(value: &str, max: usize) -> bool {
    !value.trim().is_empty() && value.chars().count() <= max
}

/// Parse and bound the setup before the shell performs any record reads.
pub(crate) fn parse_setup(setup: &Value, title: &str) -> Result<Setup, String> {
    let setup: Setup = serde_json::from_value(setup.clone())
        .map_err(|error| invalid(format!("This is not a valid setup: {error}")))?;
    setup.validate(title.trim())?;
    Ok(setup)
}

impl Setup {
    fn validate(&self, title: &str) -> Result<(), String> {
        if self.format != FORMAT || self.version != 1 {
            return Err(invalid(
                "This file is not a Bluink setup, or it is from a newer version.",
            ));
        }
        if !text(&self.name, 80) || !text(&self.summary, 300) {
            return Err(invalid("The setup needs a name and a one-line summary."));
        }
        if !text(title, super::folders::TITLE_LENGTH) {
            let noun = if self.folder.is_some() {
                "folder"
            } else {
                "dashboard"
            };
            return Err(invalid(format!(
                "Enter a {noun} name of at most {} characters.",
                super::folders::TITLE_LENGTH
            )));
        }
        if self.templates.len() > MAX_TEMPLATES {
            return Err(invalid(format!(
                "A setup can bring at most {MAX_TEMPLATES} templates."
            )));
        }
        if self.pages.len() > MAX_PAGES {
            return Err(invalid(format!(
                "A setup can bring at most {MAX_PAGES} pages."
            )));
        }

        Ok(())
    }

    /// Whether the setup makes a smart folder for its dashboard to go inside.
    pub(crate) const fn has_folder(&self) -> bool {
        self.folder.is_some()
    }

    /// Only these declarations/references are needed; no project-wide scan.
    pub(crate) fn required_records(&self) -> Result<BTreeSet<String>, String> {
        let mut ids = BTreeSet::new();
        // What an earlier add of this setup made, to reuse rather than copy.
        for template in &self.templates {
            ids.insert(template_id(&self.name, "template", &template.key));
        }
        for page in &self.pages {
            ids.insert(template_id(&self.name, "page", &page.key));
        }
        for property in &self.properties {
            ids.insert(super::named_items::id("property", &property.key));
        }
        for template in self.templates.iter().chain(&self.pages) {
            for key in template.values.keys().chain(&template.property_keys) {
                ids.insert(super::named_items::id("property", key));
            }
            super::snippets::validate_references_with(&template.document, |key| {
                ids.insert(super::snippets::item_id(key)?);
                Ok(())
            })?;
        }
        Ok(ids)
    }
}

/// The project's active tags, by name in any case. Merged-in duplicates keep
/// the first by ID.
fn tags_by_name(tags: &[Value]) -> HashMap<String, &Value> {
    let mut sorted: Vec<&Value> = tags.iter().collect();
    sorted.sort_by(|left, right| left["id"].as_str().cmp(&right["id"].as_str()));
    let mut result = HashMap::new();
    for tag in sorted {
        if let Some(name) = tag["content"]["name"].as_str() {
            result.entry(super::tags::name_key(name)).or_insert(tag);
        }
    }
    result
}

pub(crate) struct SetupPlan {
    /// The setup's own smart folder, when it has one.
    pub(crate) folder: Option<Value>,
    /// The dashboard, inside the new folder or All notes.
    pub(crate) dashboard: Value,
    pub(crate) related: Vec<Value>,
    /// The tags of each new template and page, by item ID, written as edges
    /// with the items.
    pub(crate) tags: BTreeMap<String, Vec<String>>,
}

/// Where a setup's records go: the new folder's place among smart folders,
/// and the dashboard's among the dashboards of the folder it goes inside.
pub(crate) struct SetupPlaces<'a> {
    pub(crate) folder: &'a str,
    pub(crate) dashboard: &'a str,
    /// All notes, which the dashboard of a setup without a folder goes inside.
    pub(crate) all_notes: &'a str,
}

/// `tags` are the project's active tag records, which a setup's tag names
/// resolve to before any new tag is made.
pub(crate) fn prepare_from_setup(
    setup: &Setup,
    title: &str,
    places: &SetupPlaces<'_>,
    records: &BTreeMap<String, Value>,
    tags: &[Value],
    timezone: &str,
    values: &mut AuthoringValues<'_>,
) -> Result<SetupPlan, String> {
    setup.validate(title.trim())?;
    let title = title.trim();

    // Declarations and references are checked and written as one change.
    let mut declarations = SetupDeclarations::prepare(records, &setup.properties, values)?;
    // Only templates and pages made now need their tags; reused ones have theirs.
    let made = |kind: &'static str| {
        move |template: &&SetupTemplate| {
            reused(records, &template_id(&setup.name, kind, &template.key)).is_none()
        }
    };
    let (tag_ids, tag_items) = tag_items(
        tags,
        setup
            .templates
            .iter()
            .filter(made("template"))
            .chain(setup.pages.iter().filter(made("page"))),
        values,
    )?;

    let templates = template_items(
        &setup.name,
        records,
        &setup.templates,
        "template",
        &mut declarations,
        &tag_ids,
        timezone,
        values,
    )?;
    let pages = template_items(
        &setup.name,
        records,
        &setup.pages,
        "page",
        &mut declarations,
        &tag_ids,
        timezone,
        values,
    )?;
    let keys = super::folders::SpecKeys {
        templates: Some(&templates.ids),
        pages: Some(&pages.ids),
        dashboards: None,
    };
    // A new folder's identity comes first: its dashboard goes inside it, and
    // it opens on that dashboard.
    let folder_id = setup
        .folder
        .as_ref()
        .map(|_| values.next_id())
        .transpose()?;
    let dashboard_id = values.next_id()?;
    let dashboard = setup.dashboard.instantiate(
        &super::dashboards::NewDashboardPlace {
            id: &dashboard_id,
            title,
            position: places.dashboard,
            folder: folder_id.as_deref().unwrap_or(places.all_notes),
            all_notes: Some(places.all_notes),
        },
        &keys,
        timezone,
        values,
    )?;
    let folder = setup
        .folder
        .as_ref()
        .zip(folder_id.as_deref())
        .map(|(spec, id)| {
            spec.instantiate(
                &super::folders::NewFolderPlace {
                    id,
                    title,
                    position: places.folder,
                    builtin: None,
                    default_dashboard: Some(&dashboard_id),
                },
                &keys,
                timezone,
                values,
            )
        })
        .transpose()?;

    let related: Vec<Value> = declarations
        .items
        .into_iter()
        .chain(tag_items)
        .chain(templates.items)
        .chain(pages.items)
        .collect();
    let tags = templates.tags.into_iter().chain(pages.tags).collect();
    Ok(SetupPlan {
        folder,
        dashboard,
        related,
        tags,
    })
}

/// A setup's templates as new items and their IDs by setup key.
struct PreparedTemplates {
    ids: HashMap<String, String>,
    items: Vec<Value>,
    /// Each item's tags, by item ID; items without tags are absent.
    tags: BTreeMap<String, Vec<String>>,
}

/// The identity of a setup's template or page, one for each setup and key,
/// so adding a setup again reuses what an earlier add made instead of making
/// copies (Project ×3, two Inboxes), as its properties are reused.
pub(crate) fn template_id(setup: &str, kind: &str, key: &str) -> String {
    super::named_items::id(
        kind,
        &format!("setup:{}:{key}", setup.trim().to_lowercase()),
    )
}

/// The active record at `id`, which a setup reuses as it stands, edits and
/// all. An archived one is made again, as the setup has it, in its place.
fn reused<'a>(records: &'a BTreeMap<String, Value>, id: &str) -> Option<&'a Value> {
    records
        .get(id)
        .filter(|record| record["meta"]["state"] == "active")
}

/// The setup's templates or pages, as items of `kind` to write, by setup key,
/// with their tag names as the tag IDs in `tag_ids`. One an earlier add of
/// the setup made, still active, is named by its ID and not written.
#[expect(
    clippy::too_many_arguments,
    reason = "Templates and pages are prepared alike from the same setup facts."
)]
fn template_items(
    setup_name: &str,
    records: &BTreeMap<String, Value>,
    setup: &[SetupTemplate],
    kind: &str,
    declarations: &mut SetupDeclarations,
    tag_ids: &HashMap<String, String>,
    timezone: &str,
    values: &mut AuthoringValues<'_>,
) -> Result<PreparedTemplates, String> {
    let mut template_ids = HashMap::new();
    let mut templates = Vec::new();
    let mut item_tags = BTreeMap::new();
    for template in setup {
        let noun = if kind == "page" { "Page" } else { "Template" };
        let owner = format!("{noun} {}", template.title);
        if !text(&template.key, 64) || !text(&template.title, 160) {
            return Err(invalid(format!(
                "Each {} needs a key and a title.",
                noun.to_lowercase()
            )));
        }
        let id = template_id(setup_name, kind, &template.key);
        if template_ids
            .insert(template.key.clone(), id.clone())
            .is_some()
        {
            return Err(invalid(format!("{noun} {} appears twice.", template.key)));
        }
        if reused(records, &id).is_some() {
            continue;
        }
        let mut meta = Map::new();
        for (key, value) in &template.values {
            if ENVELOPE_KEYS.contains(&key.as_str()) {
                return Err(invalid(format!("{owner} cannot set {key}.")));
            }
            declarations.check(records, &owner, key, Some(value))?;
            meta.insert(key.clone(), value.clone());
        }
        for key in &template.property_keys {
            declarations.check(records, &owner, key, None)?;
        }
        meta.insert("type".into(), json!(kind));
        meta.insert("state".into(), json!("active"));
        meta.insert("title".into(), json!(template.title.trim()));
        if !template.property_keys.is_empty() {
            meta.insert("propertyKeys".into(), json!(template.property_keys));
        }
        let mut tags = template
            .tags
            .iter()
            .map(|name| {
                tag_ids
                    .get(&super::tags::name_key(name))
                    .cloned()
                    .ok_or_else(|| invalid(format!("{owner} uses an unknown tag {name}.")))
            })
            .collect::<Result<Vec<_>, _>>()?;
        tags.sort_unstable();
        tags.dedup();
        if !tags.is_empty() {
            item_tags.insert(id.clone(), tags);
        }
        let item = super::assemble::assemble_item(
            &json!({"id": id, "meta": meta, "content": {"document": template.document}}),
            // An archived one made again keeps its creation.
            records.get(&id),
            timezone,
            values,
        )?;
        super::item::validate_item(&item, &id)?;
        let document = crate::domain::document::document_root(&item["content"]);
        crate::domain::document::links::validate_http_links(document, None)?;
        super::snippets::validate_references_with(document, |key| {
            let record = records
                .get(&super::snippets::item_id(key)?)
                .ok_or_else(|| format!("Snippet {key} does not exist."))?;
            if record["meta"]["state"] != "active" {
                return Err(format!("Snippet {key} is archived."));
            }
            Ok(())
        })?;
        templates.push(item);
    }
    Ok(PreparedTemplates {
        ids: template_ids,
        items: templates,
        tags: item_tags,
    })
}

/// The tag ID for each tag name the templates use, by name in any case, and
/// new tags for the names no active tag has.
fn tag_items<'a>(
    tags: &[Value],
    templates: impl Iterator<Item = &'a SetupTemplate>,
    values: &mut AuthoringValues<'_>,
) -> Result<(HashMap<String, String>, Vec<Value>), String> {
    let existing = tags_by_name(tags);
    let mut ids = HashMap::new();
    let mut tag_items = Vec::new();
    for name in templates.flat_map(|template| &template.tags) {
        super::tags::validate_name(name)?;
        let key = super::tags::name_key(name);
        if ids.contains_key(&key) {
            continue;
        }
        if let Some(id) = existing.get(&key).and_then(|tag| tag["id"].as_str()) {
            ids.insert(key, id.to_owned());
            continue;
        }
        let id = values.next_id()?;
        let item = super::assemble::assemble_item(
            &json!({"id": id, "meta": {"type": "tag", "state": "active", "title": name}, "content": {"name": name}}),
            None,
            "UTC",
            values,
        )?;
        super::item::validate_item(&item, &id)?;
        ids.insert(key, id);
        tag_items.push(item);
    }
    Ok((ids, tag_items))
}

#[cfg(test)]
mod tests {
    use super::*;

    const ALL_NOTES: &str = "22222222-2222-7222-8222-0000000000a1";

    fn properties() -> BTreeMap<String, Value> {
        super::super::config::default_user_properties()
            .into_iter()
            .map(|content| {
                let key = content["key"].as_str().unwrap();
                let id = super::super::named_items::id("property", key);
                (
                    id.clone(),
                    json!({"id":id,"meta":{"type":"property","state":"active"},"content":content}),
                )
            })
            .collect()
    }

    fn plan(setup: &Setup, title: &str, places: (&str, &str), tags: &[Value]) -> SetupPlan {
        let mut ids = (1..4096).map(|i| format!("11111111-1111-7111-8111-{i:012x}"));
        let mut values = AuthoringValues {
            timestamp: "2026-11-05T12:00:00.000Z",
            ids: &mut ids,
        };
        prepare_from_setup(
            setup,
            title,
            &SetupPlaces {
                folder: places.0,
                dashboard: places.1,
                all_notes: ALL_NOTES,
            },
            &properties(),
            tags,
            "UTC",
            &mut values,
        )
        .unwrap()
    }

    fn shipped(name: &str) -> Value {
        let source = match name {
            "para" => include_str!("../../../resources/workspace-setups/para.json"),
            "gtd" => include_str!("../../../resources/workspace-setups/gtd.json"),
            "writing-studio" => {
                include_str!("../../../resources/workspace-setups/writing-studio.json")
            }
            "research-notes" => {
                include_str!("../../../resources/workspace-setups/research-notes.json")
            }
            "content-calendar" => {
                include_str!("../../../resources/workspace-setups/content-calendar.json")
            }
            "journal" => include_str!("../../../resources/workspace-setups/journal.json"),
            _ => unreachable!("{name}"),
        };
        serde_json::from_str(source).unwrap()
    }

    #[test]
    fn a_setup_with_a_folder_puts_its_dashboard_inside_it_repeatably() {
        let setup = parse_setup(&shipped("journal"), "My journal").unwrap();
        assert!(setup.has_folder());
        let first = plan(&setup, "My journal", ("r", "i"), &[]);
        let second = plan(&setup, "My journal", ("r", "i"), &[]);
        assert_eq!(first.folder, second.folder);
        assert_eq!(first.dashboard, second.dashboard);
        assert_eq!(first.related, second.related);
        let folder = first.folder.as_ref().unwrap();
        assert_eq!(folder["modifiedAt"], "2026-11-05T12:00:00.000Z");
        assert_eq!(folder["meta"]["title"], "My journal");
        assert_eq!(folder["content"]["position"], "r");
        assert!(folder["content"].get("layout").is_none());
        assert!(folder["content"].get("builtin").is_none());
        // It opens on the setup's dashboard, inside it.
        assert_eq!(
            folder["content"]["defaultDashboardId"],
            first.dashboard["id"]
        );
        // The folder's template is one of the setup's new templates.
        let template = folder["content"]["templateId"].as_str().unwrap();
        assert!(first.related.iter().any(|item| item["id"] == template));
        // The dashboard is titled as the folder, inside it, and its widgets
        // draw on it by naming no folder of their own.
        let dashboard = &first.dashboard;
        assert_eq!(dashboard["meta"]["type"], "dashboard");
        assert_eq!(dashboard["meta"]["title"], "My journal");
        assert_eq!(dashboard["content"]["folderId"], folder["id"]);
        assert_eq!(dashboard["content"]["position"], "i");
        let widgets = dashboard["content"]["widgets"].as_array().unwrap();
        assert!(
            widgets
                .iter()
                .all(|widget| widget.get("folderId").is_none())
        );
        for item in first
            .related
            .iter()
            .chain(first.folder.iter())
            .chain(std::iter::once(&first.dashboard))
        {
            super::super::item::validate_item(item, item["id"].as_str().unwrap()).unwrap();
        }
    }

    #[test]
    fn a_setup_without_a_folder_puts_its_dashboard_inside_all_notes() {
        let mut input = shipped("para");
        input.as_object_mut().unwrap().remove("folder");
        let setup = parse_setup(&input, "Second brain").unwrap();
        assert!(!setup.has_folder());
        let plan = plan(&setup, "Second brain", ("r", "w"), &[]);
        assert!(plan.folder.is_none());
        let dashboard = &plan.dashboard;
        assert_eq!(dashboard["meta"]["title"], "Second brain");
        assert_eq!(dashboard["content"]["folderId"], ALL_NOTES);
        // A section marked for all notes is then simply on the dashboard's folder.
        assert!(
            dashboard["content"]["widgets"]
                .as_array()
                .unwrap()
                .iter()
                .all(|widget| widget.get("folderId").is_none() && widget.get("allNotes").is_none())
        );
        assert_eq!(dashboard["content"]["position"], "w");
        let widgets = dashboard["content"]["widgets"].as_array().unwrap();
        // Each tab carries the conditions the old folder's rules supplied.
        let tabs: Vec<&Value> = widgets
            .iter()
            .filter(|widget| widget["config"]["kind"] == "view")
            .flat_map(|widget| widget["config"]["tabs"].as_array().unwrap())
            .collect();
        assert_ne!(tabs.len(), 0);
        for tab in tabs {
            assert!(
                tab["query"]["clauses"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .any(|clause| clause["predicate"]["field"] == "para"),
                "{tab}"
            );
        }
        // The create buttons name new templates.
        for templates in widgets
            .iter()
            .filter_map(|widget| widget["config"]["templateIds"].as_array())
        {
            assert!(
                templates
                    .iter()
                    .all(|id| plan.related.iter().any(|item| item["id"] == *id))
            );
        }
        super::super::item::validate_item(dashboard, dashboard["id"].as_str().unwrap()).unwrap();
        // A setup's folder is optional; its dashboard is not.
        let mut input = shipped("para");
        input.as_object_mut().unwrap().remove("dashboard");
        assert!(parse_setup(&input, "Second brain").is_err());
        let mut input = shipped("journal");
        input["views"] = json!([{"title": "List", "kind": "list"}]);
        assert!(parse_setup(&input, "Journal").is_err());
    }

    #[test]
    fn every_shipped_setup_makes_a_folder_and_its_dashboard() {
        for (name, folder) in [
            ("para", true),
            ("gtd", true),
            ("writing-studio", true),
            ("research-notes", true),
            ("content-calendar", true),
            ("journal", true),
        ] {
            let setup = parse_setup(&shipped(name), "Mine").unwrap();
            assert_eq!(setup.has_folder(), folder, "{name}");
            let plan = plan(&setup, "Mine", ("r", "r"), &[]);
            assert_eq!(plan.folder.is_some(), folder, "{name}");
            let inside = plan
                .folder
                .as_ref()
                .map_or_else(|| json!(ALL_NOTES), |folder| folder["id"].clone());
            assert_eq!(plan.dashboard["content"]["folderId"], inside, "{name}");
            if let Some(folder) = &plan.folder {
                assert_eq!(
                    folder["content"]["defaultDashboardId"], plan.dashboard["id"],
                    "{name}"
                );
            }
            assert!(
                plan.dashboard["content"]["widgets"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .any(|widget| widget["config"]["kind"] == "view"),
                "{name}"
            );
        }
        // GTD's and PARA's task lists gather from every note, not only the
        // folder's; their notes views stay in the folder.
        for (name, all_notes) in [("gtd", 3), ("para", 1)] {
            let setup = parse_setup(&shipped(name), "Mine").unwrap();
            let plan = plan(&setup, "Mine", ("r", "r"), &[]);
            let widgets = plan.dashboard["content"]["widgets"].as_array().unwrap();
            let drawing_on_all = widgets
                .iter()
                .filter(|widget| widget["folderId"] == ALL_NOTES)
                .collect::<Vec<_>>();
            assert_eq!(drawing_on_all.len(), all_notes, "{name}");
            assert!(
                drawing_on_all
                    .iter()
                    .all(|widget| widget["config"]["kind"] == "tasks"),
                "{name}"
            );
            assert!(
                widgets
                    .iter()
                    .all(|widget| widget.get("allNotes").is_none())
            );
        }
    }

    #[test]
    fn setup_tags_resolve_by_name_in_any_case_or_are_created() {
        let setup = parse_setup(&shipped("gtd"), "Getting things done").unwrap();
        let review = |plan: &SetupPlan| {
            let item = plan
                .related
                .iter()
                .find(|item| item["meta"]["title"] == "Weekly review")
                .unwrap();
            assert!(item.get("tags").is_none());
            json!(plan.tags[item["id"].as_str().unwrap()])
        };
        // With no such tag, the setup makes one, named as the setup names it.
        let created = plan(&setup, "GTD", ("i", "i"), &[]);
        let tag = created
            .related
            .iter()
            .find(|item| item["meta"]["type"] == "tag")
            .unwrap();
        assert_eq!(tag["content"]["name"], "GTD review");
        assert_eq!(tag["meta"]["title"], "GTD review");
        assert_eq!(review(&created), json!([tag["id"]]));
        // An existing tag with the name in another case is reused.
        let existing = "22222222-2222-7222-8222-000000000001";
        let reused = plan(
            &setup,
            "GTD",
            ("i", "i"),
            &[
                json!({"id":existing,"meta":{"type":"tag","state":"active","title":"gtd Review"},"content":{"name":"gtd Review"}}),
            ],
        );
        assert!(
            reused
                .related
                .iter()
                .all(|item| item["meta"]["type"] != "tag")
        );
        assert_eq!(review(&reused), json!([existing]));
    }
}
