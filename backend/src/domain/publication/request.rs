// SPDX-License-Identifier: MPL-2.0
// Copyright (c) 2023–2026 BluInk

use super::{LinkDepth, OutsideLinks, PdfProfile, plan::PublicationFormat};
use crate::domain::project::identity::is_item_id;
use serde::{Deserialize, Deserializer, de::Error};
const INVALID_SOURCE: &str = "Choose a saved source and output type.";
const INVALID_PAGE_SETTINGS: &str = "Choose valid page export settings.";
const UNSAVED_DRAFT: &str = "Save the publication, then generate it.";
#[derive(Debug)]
pub(crate) enum SourceKind {
    Publication,
    Note,
    LinkedPages(LinkDepth),
}
#[derive(Debug)]
pub(crate) struct PageSettings {
    pub(crate) theme_id: String,
    pub(crate) outside_links: OutsideLinks,
    pub(crate) profile: PdfProfile,
}
#[derive(Debug, Deserialize)]
#[serde(try_from = "ExportInput")]
#[cfg_attr(test, derive(ts_rs::TS), ts(as = "ExportInput"))]
pub(crate) struct ExportRequest {
    pub(crate) source: SourceKind,
    pub(crate) id: String,
    pub(crate) format: PublicationFormat,
    pub(crate) start: bool,
    pub(crate) page: Option<PageSettings>,
    /// A publication's unsaved content, to check what the writer sees. A
    /// draft is only checked: generating makes what is saved.
    pub(crate) draft: Option<serde_json::Value>,
}
/// Dispatch by the nested source discriminator without losing field-specific errors.
#[derive(Debug)]
#[cfg_attr(test, derive(ts_rs::TS), ts(untagged))]
pub(crate) enum ExportInput {
    Note(PageExportInput<NoteSource, NoteFormat>),
    LinkedPages(PageExportInput<LinkedSource, LinkedFormat>),
    Publication(PublicationExportInput),
}
impl<'de> Deserialize<'de> for ExportInput {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        // Keep the required source at the boundary so the shared decoder can
        // report missing fields consistently across every RPC.
        #[derive(Deserialize)]
        struct Envelope {
            source: serde_json::Value,
            #[serde(flatten)]
            fields: serde_json::Map<String, serde_json::Value>,
        }
        let envelope = Envelope::deserialize(deserializer)?;
        let kind = envelope.source["kind"].as_str().map(str::to_owned);
        let mut fields = envelope.fields;
        fields.insert("source".to_owned(), envelope.source);
        let input = serde_json::Value::Object(fields);
        match kind.as_deref() {
            Some("note") => serde_json::from_value(input).map(Self::Note),
            Some("linked-pages") => serde_json::from_value(input).map(Self::LinkedPages),
            Some("publication") => serde_json::from_value(input).map(Self::Publication),
            _ => return Err(D::Error::custom(INVALID_SOURCE)),
        }
        .map_err(D::Error::custom)
    }
}
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
#[cfg_attr(test, derive(ts_rs::TS))]
pub(crate) struct PageExportInput<S, F> {
    source: S,
    format: F,
    start: bool,
    theme_id: String,
    outside_links: OutsideLinks,
    profile: PdfProfile,
}
#[derive(Debug, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub(crate) struct PublicationExportInput {
    source: PublicationSource,
    format: PublicationFormat,
    start: bool,
}
macro_rules! source {
    ($name:ident, $kind:literal) => {
        #[derive(Debug, Deserialize)]
        #[serde(tag = "kind")]
        #[cfg_attr(test, derive(ts_rs::TS))]
        pub(crate) enum $name {
            #[serde(rename = $kind)]
            Source { id: String },
        }
    };
}
source!(NoteSource, "note");
/// A linked-pages export names its page and how far to follow its links.
#[derive(Debug, Deserialize)]
#[serde(tag = "kind")]
#[cfg_attr(test, derive(ts_rs::TS))]
pub(crate) enum LinkedSource {
    #[serde(rename = "linked-pages")]
    Source { id: String, depth: LinkDepth },
}
#[derive(Debug, Deserialize)]
#[serde(tag = "kind")]
#[cfg_attr(test, derive(ts_rs::TS))]
pub(crate) enum PublicationSource {
    #[serde(rename = "publication")]
    Source {
        id: String,
        /// Its unsaved content, checked in place of the saved one.
        #[serde(default)]
        #[cfg_attr(test, ts(as = "Option<super::PublicationContent>", optional))]
        draft: Option<serde_json::Value>,
    },
}
#[derive(Debug, Deserialize)]
#[serde(rename_all = "snake_case")]
#[cfg_attr(test, derive(ts_rs::TS))]
pub(crate) enum NoteFormat {
    Pdf,
    Docx,
    Epub,
    Html,
}
#[derive(Debug, Deserialize)]
#[serde(rename_all = "snake_case")]
#[cfg_attr(test, derive(ts_rs::TS))]
pub(crate) enum LinkedFormat {
    Pdf,
    Docx,
    Epub,
    Site,
}
impl TryFrom<ExportInput> for ExportRequest {
    type Error = &'static str;
    fn try_from(input: ExportInput) -> Result<Self, Self::Error> {
        let mut draft = None;
        let (source, id, format, start, page) = match input {
            ExportInput::Publication(request) => {
                let PublicationSource::Source { id, draft: unsaved } = request.source;
                if unsaved.is_some() && request.start {
                    return Err(UNSAVED_DRAFT);
                }
                draft = unsaved;
                (
                    SourceKind::Publication,
                    id,
                    request.format,
                    request.start,
                    None,
                )
            }
            ExportInput::Note(request) => {
                let NoteSource::Source { id } = request.source;
                let format = match request.format {
                    NoteFormat::Pdf => PublicationFormat::Pdf,
                    NoteFormat::Docx => PublicationFormat::Docx,
                    NoteFormat::Epub => PublicationFormat::Epub,
                    NoteFormat::Html => PublicationFormat::Html,
                };
                (
                    SourceKind::Note,
                    id,
                    format,
                    request.start,
                    Some(PageSettings {
                        theme_id: request.theme_id,
                        outside_links: request.outside_links,
                        profile: request.profile,
                    }),
                )
            }
            ExportInput::LinkedPages(request) => {
                let LinkedSource::Source { id, depth } = request.source;
                let format = match request.format {
                    LinkedFormat::Pdf => PublicationFormat::Pdf,
                    LinkedFormat::Docx => PublicationFormat::Docx,
                    LinkedFormat::Epub => PublicationFormat::Epub,
                    LinkedFormat::Site => PublicationFormat::Site,
                };
                (
                    SourceKind::LinkedPages(depth),
                    id,
                    format,
                    request.start,
                    Some(PageSettings {
                        theme_id: request.theme_id,
                        outside_links: request.outside_links,
                        profile: request.profile,
                    }),
                )
            }
        };
        if !is_item_id(&id) {
            return Err(INVALID_SOURCE);
        }
        if page.as_ref().is_some_and(|settings| {
            settings.theme_id.trim().is_empty()
                || (format != PublicationFormat::Pdf
                    && matches!(settings.profile, PdfProfile::Accessible))
        }) {
            return Err(INVALID_PAGE_SETTINGS);
        }
        Ok(Self {
            source,
            id,
            format,
            start,
            page,
            draft,
        })
    }
}
#[cfg(test)]
fn validate_export_request(request: &serde_json::Value) -> Result<(), String> {
    serde_json::from_value::<ExportRequest>(request.clone())
        .map(|_| ())
        .map_err(|error| error.to_string())
}

#[cfg(test)]
mod tests {
    use serde_json::{Value, json};

    use super::validate_export_request;

    const ID: &str = "e26690c4-8a2e-569a-8d9b-212a2772127e";

    fn request(kind: &str, format: &str) -> Value {
        let source = if kind == "linked-pages" {
            json!({ "kind": kind, "id": ID, "depth": "direct" })
        } else {
            json!({ "kind": kind, "id": ID })
        };
        json!({
            "source": source,
            "format": format,
            "start": false,
            "themeId": "classic",
            "outsideLinks": "error",
            "profile": "default"
        })
    }

    #[test]
    fn accepts_only_supported_source_and_format_pairs() {
        for (kind, format) in [
            ("note", "pdf"),
            ("note", "docx"),
            ("note", "epub"),
            ("note", "html"),
            ("linked-pages", "pdf"),
            ("linked-pages", "docx"),
            ("linked-pages", "epub"),
            ("linked-pages", "site"),
            ("publication", "pdf"),
            ("publication", "docx"),
            ("publication", "epub"),
            ("publication", "html"),
            ("publication", "site"),
        ] {
            assert_eq!(validate_export_request(&request(kind, format)), Ok(()));
        }
        assert_eq!(
            validate_export_request(&json!({
                "source": { "kind": "publication", "id": ID },
                "format": "site",
                "start": true
            })),
            Ok(())
        );
        for (kind, format) in [("note", "site"), ("linked-pages", "html"), ("other", "pdf")] {
            assert!(validate_export_request(&request(kind, format)).is_err());
        }
        // A linked-pages export says how far to follow links.
        for depth in [json!(null), json!("everything")] {
            let mut invalid = request("linked-pages", "pdf");
            invalid["source"]["depth"] = depth;
            assert!(validate_export_request(&invalid).is_err());
        }
        for depth in ["direct", "two-levels", "reachable"] {
            let mut valid = request("linked-pages", "pdf");
            valid["source"]["depth"] = json!(depth);
            assert_eq!(validate_export_request(&valid), Ok(()));
        }
    }

    #[test]
    fn rejects_missing_source_fields_and_invalid_page_settings() {
        for invalid in [
            json!(null),
            json!({ "source": { "kind": "note", "id": "bad" }, "format": "pdf", "start": false }),
            json!({ "source": { "kind": "note", "id": ID }, "format": "docx", "start": false }),
            json!({ "source": { "kind": "note", "id": ID }, "format": "pdf", "start": "yes" }),
        ] {
            assert!(validate_export_request(&invalid).is_err());
        }
        for (field, value) in [
            ("themeId", json!("  ")),
            ("outsideLinks", json!("ignore")),
            ("profile", json!("draft")),
        ] {
            let mut invalid = request("note", "pdf");
            invalid[field] = value;
            assert!(validate_export_request(&invalid).is_err());
        }
        for (kind, format) in [
            ("note", "docx"),
            ("note", "epub"),
            ("linked-pages", "docx"),
            ("linked-pages", "epub"),
            ("note", "html"),
            ("linked-pages", "site"),
        ] {
            let mut invalid = request(kind, format);
            invalid["profile"] = json!("accessible");
            assert!(validate_export_request(&invalid).is_err());
        }
    }
}
