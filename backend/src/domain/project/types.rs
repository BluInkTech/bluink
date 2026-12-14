// SPDX-License-Identifier: MPL-2.0
// Copyright (c) 2023–2026 BluInk

//! Typed portable values shared by canonical validation and browser DTOs.

use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeMap;

/// JSON owned and narrowed by an editor or feature, rather than the transport.
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(transparent)]
#[cfg_attr(test, derive(ts_rs::TS), ts(type = "unknown"))]
pub(crate) struct OpaqueJson(pub(crate) Value);

macro_rules! vocabulary {
    ($name:ident { $($variant:ident => $value:literal),+ $(,)? }) => {
        #[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq, Eq)]
        #[cfg_attr(test, derive(ts_rs::TS))]
        pub(crate) enum $name { $(#[serde(rename = $value)] $variant),+ }
        #[allow(dead_code, reason = "Wire vocabularies also supply generated browser constants.")]
        impl $name {
            pub(crate) const fn as_str(self) -> &'static str { match self { $(Self::$variant => $value),+ } }
            pub(crate) const VALUES: &'static [(&'static str, &'static str)] = &[$((stringify!($variant), $value)),+];
        }
    };
}
vocabulary!(ItemType { Page => "page", SmartFolder => "smart_folder", Dashboard => "dashboard", Goal => "goal", Setting => "setting", Publication => "publication", Task => "task", Tag => "tag", Label => "label", Property => "property", Snippet => "snippet", Template => "template", Conflict => "conflict" });
vocabulary!(ItemState { Active => "active", Archived => "archived" });
vocabulary!(FacetKind { Tag => "tag", Label => "label", Field => "field" });
vocabulary!(ChoiceColor { Neutral => "neutral", Blue => "blue", Green => "green", Amber => "amber", Purple => "purple", Rose => "rose", Cyan => "cyan" });
vocabulary!(MetadataFieldValueType { Text => "text", Url => "url", Email => "email", Tel => "tel", Number => "number", Checkbox => "checkbox", Date => "date", DateTime => "dateTime", Timestamp => "timestamp", Select => "select", MultiSelect => "multiSelect", Language => "language", Color => "color", Image => "image", Rating => "rating", Page => "page" });
vocabulary!(FieldSource { Registered => "registered", Inferred => "inferred", Builtin => "builtin" });
vocabulary!(ViewKind { List => "list", Cards => "cards", Table => "table", Board => "board", Calendar => "calendar", Count => "count", Map => "map" });
vocabulary!(TaskStatus { Open => "open", Completed => "completed" });
vocabulary!(CalendarGranularity { Day => "day", Month => "month", Year => "year" });
vocabulary!(GoalScope { AllNotes => "all_notes", Folder => "folder" });
vocabulary!(CoverGradient { Dawn => "dawn", Sea => "sea", Meadow => "meadow", Dusk => "dusk", Bloom => "bloom", Grove => "grove" });

/// An item's icon: a bundled symbol tinted by the item's colour, an emoji, or
/// an image uploaded to the item's own assets.
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub(crate) enum ItemIcon {
    Symbol { name: String },
    Emoji { value: String },
    Image { url: String },
}

/// An item's cover. Without one, the cover is a wash of the item's colour.
/// An image's `position` is its vertical focal point, as a percentage.
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub(crate) enum ItemCover {
    Gradient { name: CoverGradient },
    Image { url: String, position: u8 },
}

#[derive(Clone, Debug, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
#[cfg_attr(test, derive(ts_rs::TS), ts(optional_fields))]
pub(crate) struct Metadata {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) state: Option<ItemState>,
    #[serde(rename = "type", skip_serializing_if = "Option::is_none")]
    pub(crate) item_type: Option<ItemType>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) title: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) summary: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) image: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) color: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) icon: Option<ItemIcon>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) cover: Option<ItemCover>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) property_keys: Option<Vec<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) lang: Option<String>,
    #[serde(flatten)]
    pub(crate) properties: BTreeMap<String, OpaqueJson>,
}

/// One step of a task's checklist: part of that task, never a task of its own.
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub(crate) struct TaskChecklistItem {
    pub(crate) id: String,
    pub(crate) text: String,
    pub(crate) done: bool,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub(crate) enum TaskChange {
    Create {
        text: String,
    },
    /// Rewrite the task's text, and its note and checklist when given; an
    /// empty note or checklist removes it.
    Edit {
        #[serde(rename = "taskId")]
        task_id: String,
        revision: String,
        text: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[cfg_attr(test, ts(optional))]
        notes: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[cfg_attr(test, ts(optional))]
        checklist: Option<Vec<TaskChecklistItem>>,
    },
    Complete {
        #[serde(rename = "taskId")]
        task_id: String,
        revision: String,
    },
    Reopen {
        #[serde(rename = "taskId")]
        task_id: String,
        revision: String,
    },
    Delete {
        #[serde(rename = "taskId")]
        task_id: String,
        revision: String,
    },
    /// Bring a deleted task back to its page, as Undo does.
    Restore {
        #[serde(rename = "taskId")]
        task_id: String,
        revision: String,
    },
    /// Give the task to another page, such as a project clarified from the inbox.
    Move {
        #[serde(rename = "taskId")]
        task_id: String,
        revision: String,
        #[serde(rename = "toNoteId")]
        to_note_id: String,
    },
}

vocabulary!(ParagraphKind { Paragraph => "paragraph" });
vocabulary!(TextKind { Text => "text" });
vocabulary!(ReferenceMarkKind { Strong => "strong", Emphasis => "emphasis", Underline => "underline", Strike => "strike", Code => "code", Link => "link", Superscript => "superscript", Subscript => "subscript" });

#[derive(Clone, Debug, Deserialize, Serialize)]
#[cfg_attr(test, derive(ts_rs::TS), ts(optional_fields))]
#[serde(deny_unknown_fields)]
pub(crate) struct ReferenceParagraph {
    #[serde(rename = "type")]
    pub(crate) kind: ParagraphKind,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) content: Option<Vec<ReferenceText>>,
}
#[derive(Clone, Debug, Deserialize, Serialize)]
#[cfg_attr(test, derive(ts_rs::TS), ts(optional_fields))]
#[serde(deny_unknown_fields)]
pub(crate) struct ReferenceText {
    #[serde(rename = "type")]
    pub(crate) kind: TextKind,
    pub(crate) text: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) marks: Option<Vec<ReferenceMark>>,
}
#[derive(Clone, Debug, Deserialize, Serialize)]
#[cfg_attr(test, derive(ts_rs::TS), ts(optional_fields))]
#[serde(deny_unknown_fields)]
pub(crate) struct ReferenceMark {
    #[serde(rename = "type")]
    pub(crate) kind: ReferenceMarkKind,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) attrs: Option<LinkAttributes>,
}
#[derive(Clone, Debug, Deserialize, Serialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(deny_unknown_fields)]
pub(crate) struct LinkAttributes {
    pub(crate) href: String,
}

/// How one choice of a select property looks wherever it shows. Without an
/// entry, the browser picks its colour.
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub(crate) struct ChoiceAppearance {
    pub(crate) color: ChoiceColor,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
#[cfg_attr(test, derive(ts_rs::TS), ts(optional_fields))]
pub(crate) struct ViewTableColumn {
    pub(crate) field: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) label: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) hidden: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) width: Option<f64>,
}
#[derive(Clone, Debug, Deserialize, Serialize)]
#[cfg_attr(test, derive(ts_rs::TS), ts(optional_fields))]
pub(crate) struct ViewBoardColumn {
    pub(crate) id: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) hidden: Option<bool>,
}
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
#[cfg_attr(test, derive(ts_rs::TS), ts(optional_fields))]
pub(crate) struct ViewTablePresentation {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) columns: Option<Vec<ViewTableColumn>>,
    /// The choice property whose values group the rows, each group under a heading.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) group_by: Option<String>,
}
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
#[cfg_attr(test, derive(ts_rs::TS), ts(optional_fields))]
pub(crate) struct ViewBoardPresentation {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) group_by: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) columns: Option<Vec<ViewBoardColumn>>,
}

vocabulary!(WritingGoalKind { WritingChallenge => "writing_challenge" });
#[derive(Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
#[cfg_attr(test, derive(ts_rs::TS), ts(optional_fields))]
pub(crate) struct WritingGoalContent {
    pub(crate) kind: WritingGoalKind,
    pub(crate) scope: GoalScope,
    /// The smart folder a `folder` goal counts, with its query as captured.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) folder_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) query: Option<crate::domain::project::query::QueryDocument>,
    pub(crate) start_date: String,
    pub(crate) end_date: String,
    pub(crate) daily_word_target: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) total_word_target: Option<u64>,
}
