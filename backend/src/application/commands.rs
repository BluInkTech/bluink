// SPDX-License-Identifier: MPL-2.0
// Copyright (c) 2023–2026 BluInk

//! One-shot project actions. Process argument parsing, path resolution and
//! stdout presentation belong to the host; it hands over typed requests with
//! absolute paths. Reusable project work uses the same services as HTTP.
use super::{
    Application,
    error::{Result, internal_error, internal_message, invalid_request},
};
use crate::domain::project::query::{
    Comparison, Condition, Polarity, Predicate, QueryDocument, QuerySort, SortDirection, TextMode,
};
use crate::domain::project::types::ItemType;
use crate::domain::publication::{
    self, LinkDepth, OutsideLinks, PdfProfile, plan::PublicationFormat,
};
use crate::export_jobs::{self, plan_page};
use serde::Serialize;
use serde_json::{Map, Value};
use std::path::{Path, PathBuf};

mod history;

pub(crate) use history::{RestoreRequest, SyncRequest};

/// One CLI action on a project. Paths are absolute.
pub(crate) enum CommandRequest {
    Export(ExportRequest),
    Publication(PublicationRequest),
    List(ListRequest),
    History(crate::versioning::model::HistoryRequest),
    Restore(RestoreRequest),
    Sync(SyncRequest),
}

/// A single note as a file, or with the notes it links to.
pub(crate) struct ExportRequest {
    /// pdf, docx, epub or html; a linked HTML export becomes a site.
    pub(crate) format: PublicationFormat,
    pub(crate) note: String,
    /// None checks and plans without generating a file.
    pub(crate) output: Option<PathBuf>,
    /// Some follows internal links to this depth.
    pub(crate) linked: Option<LinkDepth>,
    pub(crate) outside: OutsideLinks,
    pub(crate) profile: PdfProfile,
    pub(crate) theme: String,
    pub(crate) trust: Option<String>,
}

pub(crate) enum PublicationRequest {
    Create {
        input: PathBuf,
    },
    Inspect {
        id: String,
    },
    Plan {
        id: String,
        format: PublicationFormat,
    },
    Generate {
        id: String,
        format: PublicationFormat,
        output: PathBuf,
        trust: Option<String>,
    },
}

/// Active notes or Publications, most recently changed first.
pub(crate) struct ListRequest {
    pub(crate) kind: ItemType,
    pub(crate) search: Option<String>,
    pub(crate) limit: u32,
}

/// What the host needs to find an item again.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct ListedItem {
    pub(crate) id: String,
    pub(crate) title: String,
    pub(crate) modified_at: String,
}

#[derive(Serialize)]
#[serde(tag = "kind", content = "value", rename_all = "snake_case")]
pub(crate) enum CommandResult {
    PagePlan(Box<publication::page::PagePlan>),
    PublicationPlan(Box<publication::plan::PublicationPlan>),
    PublicationGenerated(export_jobs::Generation),
    Item(Value),
    Items(Vec<ListedItem>),
    Text(String),
    History(crate::versioning::model::HistoryPage),
    RestorePreview(history::ReviewedRestore),
    Restored(crate::versioning::model::HistoryStatus),
    Sync(crate::versioning::sync::model::SyncStatus),
    Cloned(crate::versioning::sync::model::ClonedProject),
}

/// Exactly 64 lowercase hexadecimal characters.
pub(crate) fn is_theme_hash(hash: &str) -> bool {
    hash.len() == 64
        && hash
            .bytes()
            .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
}

fn checked_id(id: &str) -> Result<&str> {
    if crate::domain::project::identity::is_item_id(id) {
        Ok(id)
    } else {
        Err(invalid_request(format!("Invalid Bluink item id: {id}")))
    }
}

fn require_absolute(path: &Path) -> Result<()> {
    if path.is_absolute() {
        Ok(())
    } else {
        Err(invalid_request("Command paths must be absolute."))
    }
}

impl Application {
    pub(crate) fn export_resources(&self) -> export_jobs::Resources<'_> {
        export_jobs::Resources {
            web_fonts: self.options.web_font_folder.as_deref(),
            pdf_fonts: self.options.pdf_font_folder.as_deref(),
            docx_fonts: self.options.docx_font_folder.as_deref(),
            renderer: self.options.pdf_renderer.as_ref(),
            cancelled: None,
        }
    }

    #[tracing::instrument(level = "debug", skip_all)]
    pub(crate) fn execute_command(&self, request: CommandRequest) -> Result<CommandResult> {
        self.check_running()?;
        // Cloning uses only the user credential store and a new destination;
        // it must not create a project in the current working directory.
        if let CommandRequest::Sync(SyncRequest::Clone {
            origin,
            destination,
        }) = &request
        {
            return self.command_clone(origin, destination);
        }
        if !self.root.join(crate::store::DATABASE_NAME).is_file() {
            return Err(invalid_request(format!(
                "No Bluink project exists at {}.\nCreate one with `bluink init`, or choose a project folder with --project <folder>.",
                self.root.display()
            )));
        }
        self.initialize_sync()?;
        match request {
            CommandRequest::Export(export) => self.command_export(&export),
            CommandRequest::Publication(publication) => self.command_publication(&publication),
            CommandRequest::List(list) => self.command_list(&list),
            CommandRequest::History(history) => {
                self.read_history(history).map(CommandResult::History)
            }
            CommandRequest::Restore(restore) => self.command_restore(&restore),
            CommandRequest::Sync(sync) => self.command_sync(&sync),
        }
    }

    fn command_list(&self, request: &ListRequest) -> Result<CommandResult> {
        let field = |field: &str, value: &str| Condition {
            polarity: Polarity::Required,
            predicate: Predicate::Field {
                field: field.to_owned(),
                operator: Comparison::Match,
                value: value.to_owned(),
            },
        };
        let mut clauses = vec![
            field("type", request.kind.as_str()),
            field("state", "active"),
        ];
        if let Some(search) = &request.search {
            clauses.extend(search.split_whitespace().map(|term| Condition {
                polarity: Polarity::Required,
                predicate: Predicate::Text {
                    value: term.to_owned(),
                    mode: if crate::structured_query::document::is_text_term(term) {
                        TextMode::Terms
                    } else {
                        TextMode::Phrase
                    },
                },
            }));
        }
        let result = self.query_items(crate::records::items::QueryItemsRequest {
            query: QueryDocument {
                version: 1,
                clauses,
                sort: vec![QuerySort {
                    field: "modified".to_owned(),
                    direction: SortDirection::Desc,
                }],
            },
            options: crate::records::items::ReadOptions::default(),
            limit: Some(request.limit),
            offset: None,
        })?;
        Ok(CommandResult::Items(
            result
                .items
                .into_iter()
                .map(|item| ListedItem {
                    id: item.id,
                    title: item.meta.title.unwrap_or_default(),
                    modified_at: item.modified_at,
                })
                .collect(),
        ))
    }

    /// Reports a linked-pages plan, or generates it when an output is named.
    fn generate_linked(
        &self,
        plan: publication::plan::PublicationPlan,
        output: Option<&Path>,
        trust: Option<&str>,
    ) -> Result<CommandResult> {
        let Some(output) = output else {
            return Ok(CommandResult::PublicationPlan(Box::new(plan)));
        };
        let generated = export_jobs::render_publication(
            &self.root,
            &plan,
            output,
            trust,
            &self.export_resources(),
        )?;
        Ok(CommandResult::Text(generated.output))
    }

    fn command_export(&self, request: &ExportRequest) -> Result<CommandResult> {
        let _operation = self.begin_operation()?;
        let format = request.format;
        if !matches!(
            format,
            PublicationFormat::Pdf
                | PublicationFormat::Docx
                | PublicationFormat::Epub
                | PublicationFormat::Html
        ) {
            return Err(invalid_request(
                "Export a note as pdf, docx, epub or html. Use bluink publication for books and sites.",
            ));
        }
        if format != PublicationFormat::Pdf && matches!(request.profile, PdfProfile::Accessible) {
            return Err(invalid_request("--profile applies only to PDF."));
        }
        if request
            .trust
            .as_deref()
            .is_some_and(|hash| !is_theme_hash(hash))
        {
            return Err(invalid_request(
                "--trust-theme-sha256 needs a 64-character lowercase hash.",
            ));
        }
        if request.theme.is_empty() {
            return Err(invalid_request("--theme needs a theme ID."));
        }
        if let Some(output) = &request.output {
            require_absolute(output)?;
        }
        let id = checked_id(&request.note)?;
        let output = request.output.as_deref();
        let trust = request.trust.as_deref();
        let theme = request.theme.as_str();
        let outside = request.outside.clone();
        if let Some(depth) = request.linked {
            let format = if format == PublicationFormat::Html {
                PublicationFormat::Site
            } else {
                format
            };
            let plan = export_jobs::plan_linked_pages(
                &self.root,
                id,
                format,
                theme,
                outside,
                request.profile,
                depth,
                &mut |_, _| true,
            )?;
            return self.generate_linked(plan, output, trust);
        }
        let plan = plan_page(&self.root, id, theme, outside, format, request.profile)
            .map_err(internal_error)?;
        let Some(output) = output else {
            return Ok(CommandResult::PagePlan(Box::new(plan)));
        };
        let resources = self.export_resources();
        let path = match format {
            PublicationFormat::Html => {
                export_jobs::render_article(&self.root, &plan, Some(output), trust, &resources)?
                    .output
                    .ok_or_else(|| {
                        internal_message("HTML generation did not return its output path.")
                    })?
            }
            PublicationFormat::Pdf => {
                export_jobs::render_note_pdf(&self.root, &plan, output, trust, &resources)?.output
            }
            PublicationFormat::Epub => {
                export_jobs::render_note_epub(&self.root, &plan, output, &resources)?.output
            }
            PublicationFormat::Docx => {
                export_jobs::render_note_docx(&self.root, &plan, output, trust, &resources)?.output
            }
            PublicationFormat::Site => unreachable!("standalone formats were validated"),
        };
        Ok(CommandResult::Text(path))
    }

    fn command_publication(&self, request: &PublicationRequest) -> Result<CommandResult> {
        let (id, format, output, trust) = match request {
            PublicationRequest::Create { input } => return self.create_publication(input),
            PublicationRequest::Inspect { id } => {
                let _operation = self.begin_operation()?;
                let id = checked_id(id)?;
                let item = crate::store::snapshots::read_project_item(&self.root, id)?
                    .filter(|item| item["meta"]["type"] == "publication")
                    .ok_or_else(|| invalid_request(format!("Publication {id} does not exist.")))?;
                return Ok(CommandResult::Item(item));
            }
            PublicationRequest::Plan { id, format } => (id, *format, None, None),
            PublicationRequest::Generate {
                id,
                format,
                output,
                trust,
            } => {
                require_absolute(output)?;
                if trust.as_deref().is_some_and(|hash| !is_theme_hash(hash)) {
                    return Err(invalid_request(
                        "--trust-theme-sha256 needs a 64-character lowercase hash.",
                    ));
                }
                (id, *format, Some(output), trust.as_deref())
            }
        };
        let _operation = self.begin_operation()?;
        let plan = export_jobs::plan_publication(&self.root, checked_id(id)?, format)?;
        if let Some(output) = output {
            return Ok(CommandResult::PublicationGenerated(
                export_jobs::render_publication(
                    &self.root,
                    &plan,
                    output,
                    trust,
                    &self.export_resources(),
                )?,
            ));
        }
        Ok(CommandResult::PublicationPlan(Box::new(plan)))
    }

    fn create_publication(&self, input: &Path) -> Result<CommandResult> {
        require_absolute(input)?;
        let operation = self.begin_operation()?;
        let value: Value =
            serde_json::from_slice(&std::fs::read(input)?).map_err(invalid_request)?;
        let title = value["title"]
            .as_str()
            .filter(|title| !title.trim().is_empty())
            .ok_or_else(|| invalid_request("The publication input needs a title."))?;
        let description = value.get("description");
        if description.is_some_and(|description| !description.is_string()) {
            return Err(invalid_request("The publication description must be text."));
        }
        if !value["content"].is_object() {
            return Err(invalid_request(
                "The publication input needs a content object.",
            ));
        }
        let mut meta = Map::from_iter([
            ("type".to_owned(), Value::from("publication")),
            ("title".to_owned(), Value::from(title.trim())),
        ]);
        if let Some(description) = description {
            meta.insert("description".to_owned(), description.clone());
        }
        let input = super::item_writes::CreateItemRequest::new(meta, value["content"].clone());
        // create_item owns canonical validation, activity and projection invalidation.
        drop(operation);
        Ok(CommandResult::Text(self.create_item(input)?.id))
    }
}
