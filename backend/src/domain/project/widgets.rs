// SPDX-License-Identifier: MPL-2.0
// Copyright (c) 2023–2026 BluInk

//! A dashboard's widgets (its sections, in the browser) and the constraints
//! on their settings. Gallery presentation belongs to the browser.
use super::types::{ItemType, OpaqueJson};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::HashSet;

/// One of a dashboard's widgets, with its own settings, in the dashboard's
/// order. Every widget spans the dashboard; one that wants columns lays them
/// out itself.
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub(crate) struct DashboardWidget {
    pub(crate) id: String,
    /// Replaces the type's name as the widget's heading.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub(crate) title: Option<String>,
    /// A line under the heading.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub(crate) description: Option<String>,
    /// The smart folder the widget draws on; the dashboard's when absent. A
    /// folder archived or removed later shows as missing where it is used.
    #[serde(rename = "folderId", default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub(crate) folder_id: Option<String>,
    pub(crate) config: WidgetConfig,
}

/// One tab of a Notes section: a named view of what the section draws on, in
/// a layout of any kind, with its own conditions. It lives only in the
/// section, never in the folder.
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
#[cfg_attr(test, derive(ts_rs::TS))]
pub(crate) struct SectionTab {
    pub(crate) id: String,
    pub(crate) title: String,
    /// Conditions narrowing the folder's.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub(crate) query: Option<super::query::QueryDocument>,
    /// A date property each note shown can be marked reviewed in, with
    /// today's date, as a review of notes not looked at lately does.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub(crate) review_field: Option<String>,
    #[serde(flatten)]
    pub(crate) settings: super::folders::ViewSettings,
}

/// One tab of a Tasks section: a named view of its tasks, open or completed,
/// with its own conditions on the tasks, in a layout of its own.
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
#[cfg_attr(test, derive(ts_rs::TS))]
pub(crate) struct TaskTab {
    pub(crate) id: String,
    pub(crate) title: String,
    pub(crate) status: super::types::TaskStatus,
    /// Conditions on the tasks themselves, such as a context or a start date.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub(crate) query: Option<super::query::QueryDocument>,
    #[serde(flatten)]
    pub(crate) settings: TaskViewSettings,
}

/// How a Tasks section's view shows its tasks.
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub(crate) enum TaskViewSettings {
    List {},
    /// One lane per choice of this task property, such as a context.
    Board {
        #[serde(rename = "groupBy")]
        group_by: String,
    },
    /// Tasks on the days they are due.
    Calendar {},
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub(crate) enum WidgetConfig {
    ContinueWriting {
        #[serde(rename = "noteId")]
        note_id: Option<String>,
    },
    /// Links to smart folders, dashboards and notes, in order, for a
    /// dashboard that acts as an index. A target archived or removed later
    /// shows as missing where it is used.
    Links {
        links: Vec<WidgetLink>,
    },
    /// The widget's folder's notes, in one or more tabs of the section's own.
    View {
        tabs: Vec<SectionTab>,
    },
    /// The folder's tasks, or one page's, in one or more tabs of the
    /// section's own, each a view of them.
    Tasks {
        /// Only this page's tasks, with a field to add more, such as an inbox.
        #[serde(rename = "noteId", default, skip_serializing_if = "Option::is_none")]
        #[cfg_attr(test, ts(optional))]
        note_id: Option<String>,
        /// How many tasks a list shows on a dashboard.
        count: u8,
        tabs: Vec<TaskTab>,
    },
    WritingActivity {
        days: u16,
    },
    Publications {
        #[serde(rename = "publicationIds")]
        publication_ids: Vec<String>,
        count: u8,
    },
    /// Text that says what the dashboard is for; the section's name is its title.
    Introduction {
        description: String,
    },
    /// Chosen writing figures for a period, such as words today and the streak.
    WritingStats {
        stats: Vec<WritingStat>,
        days: u16,
    },
    /// The folder's writing goal: its progress, or a way to set one.
    WritingGoal {},
    /// Buttons that each start a note from one of these templates, in order.
    CreateButtons {
        #[serde(rename = "templateIds")]
        template_ids: Vec<String>,
    },
    /// Words added and deleted each day of a period, with the net change.
    WritingRhythm {
        days: u16,
    },
}

/// One entry of a Links widget: what it opens, and the words shown for it
/// in place of the target's current title.
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub(crate) struct WidgetLink {
    pub(crate) target: LinkTarget,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub(crate) label: Option<String>,
}

/// A smart folder (opened in its layout), a note or a dashboard.
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq, Hash)]
#[serde(deny_unknown_fields)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub(crate) struct LinkTarget {
    pub(crate) kind: LinkTargetKind,
    pub(crate) id: String,
}

#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq, Eq, Hash)]
#[serde(rename_all = "snake_case")]
#[cfg_attr(test, derive(ts_rs::TS))]
pub(crate) enum LinkTargetKind {
    Folder,
    Note,
    Dashboard,
}

impl LinkTargetKind {
    /// The item type a target of this kind names.
    pub(crate) const fn item_type(self) -> &'static str {
        match self {
            Self::Folder => "smart_folder",
            Self::Note => "page",
            Self::Dashboard => "dashboard",
        }
    }
}

/// A figure the Writing stats widget can show.
#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
#[cfg_attr(test, derive(ts_rs::TS))]
pub(crate) enum WritingStat {
    WordsToday,
    Streak,
    ActiveDays,
    WordsAdded,
    NetChange,
    TasksCompleted,
}

impl WidgetConfig {
    #[cfg(test)]
    pub(crate) const KINDS: [&'static str; 11] = [
        "continue_writing",
        "links",
        "view",
        "tasks",
        "writing_activity",
        "publications",
        "introduction",
        "writing_stats",
        "writing_goal",
        "writing_rhythm",
        "create_buttons",
    ];
    /// The widget type, as written in `kind`.
    pub(crate) const fn kind(&self) -> &'static str {
        match self {
            Self::ContinueWriting { .. } => "continue_writing",
            Self::Links { .. } => "links",
            Self::View { .. } => "view",
            Self::Tasks { .. } => "tasks",
            Self::WritingActivity { .. } => "writing_activity",
            Self::Publications { .. } => "publications",
            Self::Introduction { .. } => "introduction",
            Self::WritingStats { .. } => "writing_stats",
            Self::WritingGoal {} => "writing_goal",
            Self::WritingRhythm { .. } => "writing_rhythm",
            Self::CreateButtons { .. } => "create_buttons",
        }
    }
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
#[cfg_attr(test, derive(ts_rs::TS))]
pub(crate) struct WidgetConstraint {
    pub(crate) kind: String,
    pub(crate) settings: Vec<WidgetSettingConstraint>,
}

#[derive(Clone, Debug, Serialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub(crate) struct WidgetSettingConstraint {
    pub(crate) key: String,
    pub(crate) schema: SettingSchema,
}

/// What a setting accepts. Clients use it to validate and present settings.
#[derive(Clone, Debug, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
#[cfg_attr(test, derive(ts_rs::TS))]
pub(crate) enum SettingSchema {
    Integer {
        min: u16,
        max: u16,
    },
    Choice {
        options: Vec<OpaqueJson>,
    },
    /// One or more distinct values from `options`, in the order chosen.
    Choices {
        options: Vec<OpaqueJson>,
    },
    Text {
        #[serde(rename = "maxLength")]
        max_length: u32,
    },
    /// One item identifier, or `null` when `optional`.
    Item {
        #[serde(rename = "itemType")]
        item_type: ItemType,
        optional: bool,
    },
    /// An ordered list of distinct item identifiers.
    Items {
        #[serde(rename = "itemType")]
        item_type: ItemType,
    },
    /// One to `maxTabs` tabs with distinct item-style IDs, each with a title of
    /// at most `titleLength` characters and a layout's kind and settings.
    Tabs {
        #[serde(rename = "maxTabs")]
        max_tabs: u16,
        #[serde(rename = "titleLength")]
        title_length: u32,
    },
    /// An ordered list of distinct link targets, each with an optional label.
    Links {
        #[serde(rename = "maxLinks")]
        max_links: u16,
        #[serde(rename = "labelLength")]
        label_length: u32,
    },
}

fn setting(key: &str, schema: SettingSchema) -> WidgetSettingConstraint {
    WidgetSettingConstraint {
        key: key.into(),
        schema,
    }
}
fn choices(values: &[Value]) -> SettingSchema {
    SettingSchema::Choice {
        options: values.iter().cloned().map(OpaqueJson).collect(),
    }
}
fn definition(kind: &str, settings: Vec<WidgetSettingConstraint>) -> WidgetConstraint {
    WidgetConstraint {
        kind: kind.into(),
        settings,
    }
}

/// The figures the Writing stats widget can show, chosen in order.
fn writing_stats() -> WidgetSettingConstraint {
    setting(
        "stats",
        SettingSchema::Choices {
            options: [
                "words_today",
                "streak",
                "active_days",
                "words_added",
                "net_change",
                "tasks_completed",
            ]
            .map(|value| OpaqueJson(json!(value)))
            .to_vec(),
        },
    )
}

/// Tasks: the folder's, or one page's own list for capturing into, in tabs
/// that each show them open or completed, narrowed by task conditions.
fn tasks(count: WidgetSettingConstraint) -> WidgetConstraint {
    definition(
        "tasks",
        vec![
            setting(
                "noteId",
                SettingSchema::Item {
                    item_type: ItemType::Page,
                    optional: true,
                },
            ),
            count,
            tabs(),
        ],
    )
}

/// One to twelve tabs, each a view of what the section draws on.
fn tabs() -> WidgetSettingConstraint {
    setting(
        "tabs",
        SettingSchema::Tabs {
            max_tabs: MAX_TABS,
            title_length: TAB_TITLE_LENGTH,
        },
    )
}

pub(crate) fn definitions() -> Vec<WidgetConstraint> {
    let count = || setting("count", SettingSchema::Integer { min: 1, max: 50 });
    let period = || {
        setting(
            "days",
            choices(&[json!(7), json!(30), json!(90), json!(365)]),
        )
    };
    vec![
        definition(
            "continue_writing",
            vec![setting(
                "noteId",
                SettingSchema::Item {
                    item_type: ItemType::Page,
                    optional: true,
                },
            )],
        ),
        definition(
            "links",
            vec![setting(
                "links",
                SettingSchema::Links {
                    max_links: MAX_LINKS,
                    label_length: LINK_LABEL_LENGTH,
                },
            )],
        ),
        definition("view", vec![tabs()]),
        tasks(count()),
        definition("writing_activity", vec![period()]),
        definition(
            "publications",
            vec![
                setting(
                    "publicationIds",
                    SettingSchema::Items {
                        item_type: ItemType::Publication,
                    },
                ),
                count(),
            ],
        ),
        definition("writing_stats", vec![writing_stats(), period()]),
        definition("writing_rhythm", vec![period()]),
        definition("writing_goal", Vec::new()),
        definition(
            "create_buttons",
            vec![setting(
                "templateIds",
                SettingSchema::Items {
                    item_type: ItemType::Template,
                },
            )],
        ),
        definition(
            "introduction",
            vec![setting(
                "description",
                SettingSchema::Text { max_length: 10_000 },
            )],
        ),
    ]
}

fn accepts(schema: &SettingSchema, value: &Value) -> bool {
    let item_id = |value: &Value| value.as_str().is_some_and(super::identity::is_item_id);
    match schema {
        SettingSchema::Integer { min, max } => value
            .as_u64()
            .is_some_and(|number| (u64::from(*min)..=u64::from(*max)).contains(&number)),
        SettingSchema::Choice { options } => options.iter().any(|option| option.0 == *value),
        SettingSchema::Choices { options } => value.as_array().is_some_and(|values| {
            !values.is_empty()
                && values
                    .iter()
                    .all(|value| options.iter().any(|option| option.0 == *value))
                && values.iter().collect::<HashSet<_>>().len() == values.len()
        }),
        SettingSchema::Text { max_length, .. } => value
            .as_str()
            .is_some_and(|text| text.chars().count() <= *max_length as usize),
        SettingSchema::Item { optional, .. } => (*optional && value.is_null()) || item_id(value),
        SettingSchema::Items { .. } => value.as_array().is_some_and(|ids| {
            ids.iter().all(item_id) && ids.iter().collect::<HashSet<_>>().len() == ids.len()
        }),
        SettingSchema::Links {
            max_links,
            label_length,
        } => value.as_array().is_some_and(|links| {
            links.len() <= usize::from(*max_links)
                && links.iter().all(|link| {
                    item_id(&link["target"]["id"])
                        && link
                            .get("label")
                            .is_none_or(|label| one_line(label, *label_length as usize))
                })
                && links
                    .iter()
                    .map(|link| &link["target"])
                    .collect::<HashSet<_>>()
                    .len()
                    == links.len()
        }),
        SettingSchema::Tabs {
            max_tabs,
            title_length,
        } => value.as_array().is_some_and(|tabs| {
            (1..=usize::from(*max_tabs)).contains(&tabs.len())
                && tabs.iter().all(|tab| {
                    item_id(&tab["id"])
                        && one_line(&tab["title"], *title_length as usize)
                        && tab["kind"].is_string()
                })
                && tabs
                    .iter()
                    .map(|tab| &tab["id"])
                    .collect::<HashSet<_>>()
                    .len()
                    == tabs.len()
        }),
    }
}

/// A property's key, as a setting names it: 1 to 64 bytes on one line.
fn property_key(key: &str) -> bool {
    !key.is_empty() && key.len() <= 64 && !key.contains(char::is_control)
}

/// Text on one line, trimmed, of 1 to `length` characters.
pub(crate) fn one_line(value: &Value, length: usize) -> bool {
    value.as_str().is_some_and(|text| {
        !text.trim().is_empty()
            && text.trim() == text
            && text.chars().count() <= length
            && !text.contains(char::is_control)
    })
}

/// At most this many links appear in one Links widget.
pub(crate) const MAX_LINKS: u16 = 50;
/// The longest label a link may show in place of its target's title.
pub(crate) const LINK_LABEL_LENGTH: u32 = 120;

/// The longest heading a widget may replace its type's name with.
pub(crate) const TITLE_LENGTH: u32 = 80;
/// The longest line under a widget's heading, or under a dashboard's title.
pub(crate) const DESCRIPTION_LENGTH: u32 = 280;
/// At most this many tabs appear in one Notes section.
pub(crate) const MAX_TABS: u16 = 12;
/// A tab is titled as a folder is.
#[expect(
    clippy::cast_possible_truncation,
    reason = "A folder title's length is small and fixed."
)]
const TAB_TITLE_LENGTH: u32 = super::folders::TITLE_LENGTH as u32;
/// At most this many buttons appear in one Create buttons widget.
const MAX_CREATE_BUTTONS: usize = 6;

/// Check one saved widget against its type's definition.
pub(crate) fn validate(
    widget: &DashboardWidget,
    definitions: &[WidgetConstraint],
) -> Result<(), String> {
    let config = serde_json::to_value(&widget.config).map_err(|error| error.to_string())?;
    let definition = definitions
        .iter()
        .find(|definition| definition.kind == widget.config.kind())
        .ok_or_else(|| format!("Widget {} has an unknown type.", widget.id))?;
    if let Some(title) = &widget.title
        && (title.trim().is_empty()
            || title.trim() != title
            || title.chars().count() > TITLE_LENGTH as usize
            || title.contains(char::is_control))
    {
        return Err(format!(
            "Give widget {} a title of 1 to {TITLE_LENGTH} characters on one line, or none.",
            widget.id
        ));
    }
    if let Some(description) = &widget.description
        && !one_line(
            &Value::from(description.as_str()),
            DESCRIPTION_LENGTH as usize,
        )
    {
        return Err(format!(
            "Give widget {} a line of 1 to {DESCRIPTION_LENGTH} characters under its heading, or none.",
            widget.id
        ));
    }
    if widget
        .folder_id
        .as_deref()
        .is_some_and(|folder| !super::identity::is_item_id(folder))
    {
        return Err(format!(
            "Widget {} must name its smart folder by ID.",
            widget.id
        ));
    }
    for setting in &definition.settings {
        if !accepts(&setting.schema, &config[&setting.key]) {
            return Err(format!(
                "Widget {} has an invalid {}.",
                widget.id, setting.key
            ));
        }
    }
    let tab_error =
        |title: &str, error: &str| format!("Tab {title} of widget {}: {error}", widget.id);
    let version = "It needs query document version 1.";
    match &widget.config {
        WidgetConfig::View { tabs } => {
            for tab in tabs {
                if tab.query.as_ref().is_some_and(|query| query.version != 1) {
                    return Err(tab_error(&tab.title, version));
                }
                if tab
                    .review_field
                    .as_deref()
                    .is_some_and(|key| !property_key(key))
                {
                    return Err(tab_error(
                        &tab.title,
                        "Choose a date property to mark it reviewed in.",
                    ));
                }
                tab.settings
                    .validate()
                    .map_err(|error| tab_error(&tab.title, &error))?;
            }
        }
        WidgetConfig::Tasks { tabs, .. } => {
            for tab in tabs {
                if tab.query.as_ref().is_some_and(|query| query.version != 1) {
                    return Err(tab_error(&tab.title, version));
                }
                if let TaskViewSettings::Board { group_by } = &tab.settings
                    && !property_key(group_by)
                {
                    return Err(tab_error(
                        &tab.title,
                        "Choose a property to lay its lanes out by.",
                    ));
                }
            }
        }
        _ => {}
    }
    if let WidgetConfig::CreateButtons { template_ids } = &widget.config
        && template_ids.len() > MAX_CREATE_BUTTONS
    {
        return Err(format!(
            "Widget {} can start notes from at most {MAX_CREATE_BUTTONS} templates.",
            widget.id
        ));
    }
    Ok(())
}

/// A dashboard's widgets: each valid, with distinct UUIDs.
pub(crate) fn validate_all(widgets: &[DashboardWidget]) -> Result<(), String> {
    let definitions = definitions();
    let mut ids = HashSet::new();
    for widget in widgets {
        if !super::identity::is_item_id(&widget.id) || !ids.insert(widget.id.as_str()) {
            return Err("A dashboard's widgets need distinct UUIDs.".into());
        }
        validate(widget, &definitions)?;
    }
    Ok(())
}

/// The items a dashboard's widgets point at, as (item type, ID), in order:
/// the folders they draw on and the targets of their links.
pub(crate) fn references(widgets: &[DashboardWidget]) -> Vec<(&'static str, &str)> {
    let mut targets = Vec::new();
    for widget in widgets {
        if let Some(folder) = &widget.folder_id {
            targets.push(("smart_folder", folder.as_str()));
        }
        if let WidgetConfig::Links { links } = &widget.config {
            targets.extend(
                links
                    .iter()
                    .map(|link| (link.target.kind.item_type(), link.target.id.as_str())),
            );
        }
    }
    targets
}

/// A dashboard's widgets as stored, refusing fields a tab's kind does not
/// have. A tab's settings sit flattened beside its own fields, which serde
/// cannot check for strangers; a round trip can.
pub(crate) fn read_widgets(value: &Value) -> Result<Vec<DashboardWidget>, String> {
    let widgets: Vec<DashboardWidget> = serde_json::from_value(value.clone())
        .map_err(|error| format!("Invalid dashboard widgets: {error}"))?;
    for (widget, raw) in widgets.iter().zip(value.as_array().into_iter().flatten()) {
        let written: Result<Vec<Value>, _> = match &widget.config {
            WidgetConfig::View { tabs } => tabs.iter().map(serde_json::to_value).collect(),
            WidgetConfig::Tasks { tabs, .. } => tabs.iter().map(serde_json::to_value).collect(),
            _ => continue,
        };
        let written = written.map_err(|error| error.to_string())?;
        for (written, raw) in written
            .iter()
            .zip(raw["config"]["tabs"].as_array().into_iter().flatten())
        {
            if let Some(key) = raw
                .as_object()
                .into_iter()
                .flat_map(serde_json::Map::keys)
                .find(|key| written.get(key.as_str()).is_none())
            {
                return Err(format!("A tab does not have {key}."));
            }
        }
    }
    Ok(widgets)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn widget(config: Value) -> DashboardWidget {
        DashboardWidget {
            id: "01a15a12-b26a-71a4-bfd6-7bfa6551f71d".into(),
            title: None,
            description: None,
            folder_id: None,
            config: serde_json::from_value(config).unwrap(),
        }
    }

    #[test]
    fn every_type_has_constraints_and_the_starters_dashboards_are_valid() {
        let definitions = definitions();
        let kinds: HashSet<_> = definitions.iter().map(|d| d.kind.as_str()).collect();
        assert_eq!(kinds.len(), definitions.len());
        assert_eq!(kinds, WidgetConfig::KINDS.into_iter().collect());
        let (_, items) = super::super::folders::starter_items("UTC");
        let dashboards: Vec<&Value> = items
            .iter()
            .filter(|item| item["meta"]["type"] == "dashboard")
            .collect();
        assert_eq!(dashboards[0]["meta"]["title"], "Today");
        for dashboard in dashboards {
            for widget in dashboard["content"]["widgets"].as_array().unwrap() {
                validate(
                    &serde_json::from_value(widget.clone()).unwrap(),
                    &definitions,
                )
                .unwrap();
            }
        }
    }

    #[test]
    fn settings_reject_values_outside_their_schema() {
        let definitions = definitions();
        let id = "01a15a12-b26a-71a4-bfd6-7bfa6551f71d";
        for config in [
            json!({"kind":"tasks","count":0,"tabs":[{"id":id,"title":"Open","status":"open","kind":"list"}]}),
            json!({"kind":"tasks","count":51,"tabs":[{"id":id,"title":"Open","status":"open","kind":"list"}]}),
            json!({"kind":"writing_activity","days":14}),
            json!({"kind":"writing_stats","stats":[],"days":30}),
            json!({"kind":"writing_stats","stats":["streak","streak"],"days":30}),
            json!({"kind":"writing_stats","stats":["streak"],"days":14}),
            json!({"kind":"continue_writing","noteId":"not-an-id"}),
            json!({"kind":"links","links":[{"target":{"kind":"folder","id":id}},{"target":{"kind":"folder","id":id}}]}),
            json!({"kind":"links","links":[{"target":{"kind":"note","id":"not-an-id"}}]}),
            json!({"kind":"links","links":[{"target":{"kind":"dashboard","id":id},"label":""}]}),
            json!({"kind":"links","links":[{"target":{"kind":"dashboard","id":id},"label":" Padded"}]}),
            json!({"kind":"links","links":[{"target":{"kind":"dashboard","id":id},"label":"x".repeat(121)}]}),
            json!({"kind":"links","links":(0..51).map(|n| json!({"target":{"kind":"note","id":format!("01a15a12-b26a-71a4-bfd6-7bfa6551{n:04x}")}})).collect::<Vec<_>>()}),
            json!({"kind":"view","viewId":id}),
            json!({"kind":"view","tabs":[]}),
            // An introduction's title is its section's name, not a setting of its own.
            json!({"kind":"introduction","title":"","description":""}),
            json!({"kind":"create_buttons","templateIds":(1..=7).map(|n| format!("01a15a12-b26a-71a4-bfd6-7bfa6551f7{n:02}")).collect::<Vec<_>>()}),
        ] {
            assert!(
                serde_json::from_value::<WidgetConfig>(config.clone()).is_err()
                    || validate(&widget(config.clone()), &definitions).is_err(),
                "{config}"
            );
        }
        // Workspace-era kinds and placements are gone.
        for config in [
            json!({"kind":"pinned_notes","count":5,"presentation":"list"}),
            json!({"kind":"layout","query":{"version":1,"clauses":[],"sort":[]},"mode":"cards"}),
            json!({"kind":"workspace_shortcuts","workspaceIds":[]}),
            // Recent notes, Review and Count are views of a Notes section.
            json!({"kind":"recent_notes","count":5,"presentation":"list"}),
            json!({"kind":"review","query":{"version":1,"clauses":[],"sort":[]},"field":"reviewed","days":7}),
            json!({"kind":"count","query":{"version":1,"clauses":[],"sort":[]}}),
            // A Tasks section's settings are its tabs'.
            json!({"kind":"tasks","status":"open","count":5}),
        ] {
            assert!(serde_json::from_value::<WidgetConfig>(config).is_err());
        }
        assert!(
            serde_json::from_value::<DashboardWidget>(json!({
                "id": id, "home": {}, "config": {"kind":"writing_goal"}
            }))
            .is_err()
        );
        let notes = json!({"kind":"writing_goal"});
        for title in [
            "",
            "  ",
            " Drafts",
            "Two\nlines",
            &"x".repeat(TITLE_LENGTH as usize + 1),
        ] {
            let mut titled = widget(notes.clone());
            titled.title = Some(title.into());
            assert!(validate(&titled, &definitions).is_err(), "{title:?}");
        }
        let mut described = widget(notes);
        for description in ["", " Padded", "Two\nlines", &"x".repeat(281)] {
            described.description = Some(description.into());
            assert!(
                validate(&described, &definitions).is_err(),
                "{description:?}"
            );
        }
        described.description = Some("x".repeat(280));
        validate(&described, &definitions).unwrap();
        described.folder_id = Some("not-an-id".into());
        assert!(validate(&described, &definitions).is_err());
        described.folder_id = Some(id.into());
        validate(&described, &definitions).unwrap();
        assert_eq!(
            references(std::slice::from_ref(&described)),
            vec![("smart_folder", id)]
        );
        // A Notes section names no view: its tabs are its own.
        let view = widget(json!({"kind":"view","tabs":[{"id":id,"title":"All","kind":"list"}]}));
        validate(&view, &definitions).unwrap();
        assert_eq!(references(&[view]), vec![]);
    }

    #[test]
    fn notes_sections_hold_one_to_twelve_tabs_validated_as_views() {
        let definitions = definitions();
        let tab = |n: usize, settings: Value| {
            let mut tab = json!({"id": format!("01a15a12-b26a-71a4-bfd6-7bfa6551{n:04x}"), "title": format!("Tab {n}")});
            tab.as_object_mut()
                .unwrap()
                .extend(settings.as_object().unwrap().clone());
            tab
        };
        let section = |tabs: Vec<Value>| json!({"kind": "view", "tabs": tabs});
        let check = |config: Value| -> Result<(), String> {
            let widgets = read_widgets(
                &json!([{"id": "01a15a12-b26a-71a4-bfd6-7bfa6551f71d", "config": config}]),
            )?;
            validate(&widgets[0], &definitions)
        };
        let twelve = (0..12)
            .map(|n| {
                tab(
                    n,
                    json!({"kind": "table", "table": {"columns": [{"field": "title"}]}}),
                )
            })
            .collect::<Vec<_>>();
        check(section(twelve.clone())).unwrap();
        check(section(vec![
            tab(0, json!({"kind": "board", "board": {"groupBy": "meta.status"}, "query": {"version": 1, "clauses": [], "sort": []}})),
            tab(1, json!({"kind": "calendar", "field": "meta.due_date"})),
            tab(2, json!({"kind": "map", "groupBy": {"kind": "tag"}, "edges": "links", "mode": "notes"})),
        ]))
        .unwrap();
        let mut thirteen = twelve;
        thirteen.push(tab(12, json!({"kind": "list"})));
        let mut padded = tab(0, json!({"kind": "list"}));
        padded["title"] = json!(" Padded");
        let mut long = tab(0, json!({"kind": "list"}));
        long["title"] = json!("x".repeat(121));
        let mut unnamed = tab(0, json!({"kind": "list"}));
        unnamed["id"] = json!("tab-1");
        for config in [
            section(vec![]),
            section(thirteen),
            section(vec![
                tab(0, json!({"kind": "list"})),
                tab(0, json!({"kind": "cards"})),
            ]),
            section(vec![padded, long, unnamed]),
            section(vec![tab(0, json!({"kind": "calendar"}))]),
            section(vec![tab(0, json!({"kind": "calendar", "field": ""}))]),
            section(vec![tab(0, json!({"kind": "cards", "cards": ["fields"]}))]),
            section(vec![tab(0, json!({"kind": "dashboard", "widgets": []}))]),
            section(vec![tab(0, json!({"kind": "list", "cards": {}}))]),
            section(vec![tab(
                0,
                json!({"kind": "list", "folderId": "01a15a12-b26a-71a4-bfd6-7bfa6551f71d"}),
            )]),
            section(vec![tab(
                0,
                json!({"kind": "list", "query": {"version": 2, "clauses": [], "sort": []}}),
            )]),
        ] {
            assert!(check(config.clone()).is_err(), "{config}");
        }
    }

    #[test]
    fn links_point_at_folders_notes_and_dashboards_with_optional_labels() {
        let definitions = definitions();
        let folder = "01a15a12-b26a-71a4-bfd6-7bfa6551f701";
        let dashboard = "01a15a12-b26a-71a4-bfd6-7bfa6551f702";
        let note = "01a15a12-b26a-71a4-bfd6-7bfa6551f703";
        let links = widget(json!({"kind":"links","links":[
            {"target":{"kind":"folder","id":folder}},
            {"target":{"kind":"dashboard","id":dashboard},"label":"Weekly review"},
            {"target":{"kind":"note","id":note},"label":"x".repeat(120)},
            {"target":{"kind":"dashboard","id":folder},"label":"Weekly"},
        ]}));
        validate(&links, &definitions).unwrap();
        assert_eq!(
            references(std::slice::from_ref(&links)),
            vec![
                ("smart_folder", folder),
                ("dashboard", dashboard),
                ("page", note),
                ("dashboard", folder)
            ]
        );
        validate(&widget(json!({"kind":"links","links":[]})), &definitions).unwrap();
        let fifty = (0..50)
            .map(|n| json!({"target":{"kind":"note","id":format!("01a15a12-b26a-71a4-bfd6-7bfa6551{n:04x}")}}))
            .collect::<Vec<_>>();
        validate(&widget(json!({"kind":"links","links":fifty})), &definitions).unwrap();
        // Unknown kinds and fields are not links, and the folders widget is gone.
        for config in [
            json!({"kind":"links","links":[{"target":{"kind":"tag","id":note}}]}),
            // Views are gone; a dashboard's section tabs are not link targets.
            json!({"kind":"links","links":[{"target":{"kind":"view","id":note}}]}),
            json!({"kind":"links","links":[{"target":{"kind":"note","id":note},"title":"x"}]}),
            json!({"kind":"links","links":[{"target":{"kind":"note"}}]}),
            json!({"kind":"folders","folderIds":[folder]}),
        ] {
            assert!(
                serde_json::from_value::<WidgetConfig>(config.clone()).is_err(),
                "{config}"
            );
        }
        // One target once; the same ID as another kind is another target.
        let twice = widget(json!({"kind":"links","links":[
            {"target":{"kind":"note","id":note}},{"target":{"kind":"note","id":note},"label":"Again"}
        ]}));
        assert!(validate(&twice, &definitions).is_err());
        let kinds = widget(json!({"kind":"links","links":[
            {"target":{"kind":"note","id":note}},{"target":{"kind":"dashboard","id":note}}
        ]}));
        validate(&kinds, &definitions).unwrap();
    }

    #[test]
    fn a_dashboards_widgets_need_distinct_ids() {
        let one = widget(json!({"kind":"writing_goal"}));
        validate_all(std::slice::from_ref(&one)).unwrap();
        assert!(validate_all(&[one.clone(), one]).is_err());
    }

    #[test]
    fn tasks_sections_hold_tabs_of_their_own_layouts() {
        let definitions = definitions();
        let check = |config: Value| -> Result<(), String> {
            let widgets = read_widgets(
                &json!([{"id": "01a15a12-b26a-71a4-bfd6-7bfa6551f71d", "config": config}]),
            )?;
            validate(&widgets[0], &definitions)
        };
        let tab = |n: usize, settings: Value| {
            let mut tab = json!({"id": format!("01a15a12-b26a-71a4-bfd6-7bfa6551{n:04x}"), "title": format!("Tab {n}"), "status": "open"});
            tab.as_object_mut()
                .unwrap()
                .extend(settings.as_object().unwrap().clone());
            tab
        };
        let section = |tabs: Vec<Value>| json!({"kind": "tasks", "count": 5, "tabs": tabs});
        check(section(vec![
            tab(
                0,
                json!({"kind": "list", "query": {"version": 1, "clauses": [], "sort": []}}),
            ),
            tab(1, json!({"kind": "board", "groupBy": "context"})),
            tab(2, json!({"kind": "calendar", "status": "completed"})),
        ]))
        .unwrap();
        let mut inbox = section(vec![tab(0, json!({"kind": "list"}))]);
        inbox["noteId"] = json!("01a15a12-b26a-71a4-bfd6-7bfa6551f7ff");
        check(inbox).unwrap();
        for config in [
            section(vec![]),
            // A Notes layout is not a way to show tasks.
            section(vec![tab(0, json!({"kind": "table"}))]),
            section(vec![tab(0, json!({"kind": "board"}))]),
            section(vec![tab(0, json!({"kind": "board", "groupBy": ""}))]),
            section(vec![tab(0, json!({"kind": "list", "status": "waiting"}))]),
            section(vec![tab(0, json!({"kind": "list", "cards": {}}))]),
            section(vec![tab(
                0,
                json!({"kind": "list", "query": {"version": 2, "clauses": [], "sort": []}}),
            )]),
            section(vec![
                tab(0, json!({"kind": "list"})),
                tab(0, json!({"kind": "calendar"})),
            ]),
        ] {
            assert!(check(config.clone()).is_err(), "{config}");
        }
    }

    #[test]
    fn a_notes_view_may_mark_its_notes_reviewed_in_a_property() {
        let definitions = definitions();
        let check = |tab: Value| -> Result<(), String> {
            let widgets = read_widgets(
                &json!([{"id": "01a15a12-b26a-71a4-bfd6-7bfa6551f71d", "config": {"kind": "view", "tabs": [tab]}}]),
            )?;
            validate(&widgets[0], &definitions)
        };
        let id = "01a15a12-b26a-71a4-bfd6-7bfa6551f701";
        check(json!({"id": id, "title": "Due", "kind": "list", "count": 8, "reviewField": "reviewed"})).unwrap();
        check(json!({"id": id, "title": "Due", "kind": "cards", "reviewField": "reviewed"}))
            .unwrap();
        check(json!({"id": id, "title": "How many", "kind": "count"})).unwrap();
        for tab in [
            json!({"id": id, "title": "Due", "kind": "list", "reviewField": ""}),
            json!({"id": id, "title": "Due", "kind": "list", "reviewField": "two\nlines"}),
            json!({"id": id, "title": "Due", "kind": "list", "count": 0}),
            json!({"id": id, "title": "Due", "kind": "cards", "count": 5}),
            json!({"id": id, "title": "Tasks", "kind": "tasks"}),
        ] {
            assert!(check(tab.clone()).is_err(), "{tab}");
        }
    }
}
