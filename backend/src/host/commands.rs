// SPDX-License-Identifier: MPL-2.0
// Copyright (c) 2023–2026 BluInk

//! One-shot commands. Offline storage commands work on explicit folders;
//! application commands open the project, run once and stop it again.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use serde_json::Value;

use super::cli::{self, Command};
use super::project;
use super::{Lifecycle, Outcome, output, resources};
use crate::application::ApplicationOptions;
use crate::application::commands::{
    CommandRequest, ExportRequest, ListRequest, PublicationRequest, RestoreRequest, SyncRequest,
};
use crate::domain::project::types::ItemType;
use crate::domain::publication::{self, plan::PublicationFormat};
use crate::host::session::ApplicationHandle;
use crate::{store, versioning::checkpoints::portable::GitSource};

/// Paths as typed, resolved against the folder the command ran in.
struct Paths {
    cwd: PathBuf,
}

impl Paths {
    fn new() -> Result<Self, String> {
        Ok(Self {
            cwd: std::env::current_dir().map_err(|error| error.to_string())?,
        })
    }

    fn resolve(&self, value: &Path) -> PathBuf {
        project::absolute(&self.cwd, value)
    }

    /// The project a command means; commands never create one.
    fn project(&self, argument: &cli::ProjectArg) -> Result<PathBuf, String> {
        project::select(argument, &self.cwd, None).map(|selected| selected.root)
    }
}

/// Creates a project by starting its application once with the identity
/// the registry recorded, then stopping it again.
pub(super) fn create_project(
    runtime: &tokio::runtime::Runtime,
    lifecycle: &Arc<Lifecycle>,
    root: &Path,
    project_id: uuid::Uuid,
) -> anyhow::Result<()> {
    let options = application_options(root, false).map_err(anyhow::Error::msg)?;
    // Closing this short-lived application must not stop a server that goes
    // on to open the project, but a stop request still ends the creation.
    let own = Arc::new(Lifecycle::default());
    let forward = {
        let (process, own) = (Arc::clone(lifecycle), Arc::clone(&own));
        runtime.spawn(async move {
            process.requested().await;
            own.request(false);
        })
    };
    let (result, cleanup_failed) =
        runtime.block_on(with_application(&own, options, |application| async move {
            application.initialize_as(project_id).await
        }));
    forward.abort();
    result?;
    if cleanup_failed {
        anyhow::bail!(
            "The new project in {} did not close cleanly.",
            root.display()
        );
    }
    Ok(())
}

/// Register a project that import, restore or clone just created in a new
/// folder. When registration refuses it, such as a second copy of a project
/// this device holds, the new folder is discarded: nothing else used it.
fn adopted(root: &Path, replace: bool) -> Result<(), String> {
    match project::adopt(root, replace) {
        Ok(message) => {
            output::notice(&message);
            Ok(())
        }
        Err(error) => {
            if let Err(cleanup) = std::fs::remove_dir_all(root) {
                return Err(format!(
                    "{error}\nThe new copy in {} could not be removed: {cleanup}",
                    root.display()
                ));
            }
            Err(error)
        }
    }
}

/// Import a portable project, refusing a second copy before any work.
/// Reports an import's stages on stderr: each stage as it starts and ends
/// with its time, and every tenth of a long stage, so a long import is not
/// silent.
fn import_progress() -> impl FnMut(&str, usize, usize) {
    let started = std::time::Instant::now();
    let mut stage = String::new();
    let mut stage_started = started;
    let mut reported = 0;
    move |name, done, total| {
        if name != stage {
            if !stage.is_empty() {
                eprintln!(
                    "{stage}: done in {:.1} s",
                    stage_started.elapsed().as_secs_f64()
                );
            }
            name.clone_into(&mut stage);
            stage_started = std::time::Instant::now();
            reported = 0;
            eprintln!("{name}…");
        }
        let tenth = (done * 10).checked_div(total).unwrap_or(10);
        if tenth > reported && done < total {
            reported = tenth;
            eprintln!("  {done}/{total}");
        }
        if name == "Ready" {
            eprintln!("Imported in {:.1} s", started.elapsed().as_secs_f64());
        }
    }
}

fn import_from(
    source: &impl store::portable::Source,
    destination: &Path,
    replace: bool,
) -> Result<String, String> {
    let config = crate::domain::project::config::parse_project_config(
        &source
            .read_json("bluink.json")
            .map_err(|error| error.to_string())?,
    )?;
    let project_id = config["id"].as_str().ok_or("The project has no ID.")?;
    project::check_incoming(project_id, destination, replace)?;
    store::portable::import(source, destination, import_progress())
        .map_err(|error| error.to_string())?;
    adopted(destination, replace)?;
    Ok(destination.display().to_string())
}

fn storage(command: &Command, paths: &Paths) -> Result<String, String> {
    let json = |value: Result<Value, store::Error>| {
        value
            .and_then(|value| Ok(serde_json::to_string(&value)?))
            .map_err(|error| error.to_string())
    };
    let shared = |argument: &cli::ProjectArg| {
        store::Store::shared(&paths.project(argument)?).map_err(|error| error.to_string())
    };
    match command {
        Command::Import(import) => {
            let source = paths.resolve(&import.source);
            let destination = paths.resolve(&import.destination);
            project::check_length(&destination)?;
            if import.git {
                let git = GitSource::open(&source).map_err(|error| error.to_string())?;
                import_from(&git, &destination, import.replace)
            } else {
                let folder =
                    store::portable::Folder::open(&source).map_err(|error| error.to_string())?;
                import_from(&folder, &destination, import.replace)
            }
        }
        Command::Backup(backup) => {
            let store = shared(&backup.project)?;
            json(
                store::backup::create(&store, &paths.resolve(&backup.destination))
                    .and_then(|value| Ok(serde_json::to_value(value)?)),
            )
        }
        Command::ExportProject(export) => {
            let store = shared(&export.project)?;
            json(
                store::portable::export(&store, &paths.resolve(&export.destination))
                    .and_then(|value| Ok(serde_json::to_value(value)?)),
            )
        }
        Command::RestoreBackup(restore) => {
            let (source, destination) = (
                paths.resolve(&restore.source),
                paths.resolve(&restore.destination),
            );
            project::check_length(&destination)?;
            if let Some(project_id) = project::stored_project_id(&source) {
                project::check_incoming(&project_id, &destination, restore.replace)?;
            }
            let restored = json(
                store::backup::restore(&source, &destination)
                    .and_then(|value| Ok(serde_json::to_value(value)?)),
            )?;
            adopted(&destination, restore.replace)?;
            Ok(restored)
        }
        Command::RebuildProjections(project) => store::rebuild_project(&paths.project(project)?)
            .map(|generation| format!("Rebuilt query projections at generation {generation}."))
            .map_err(|error| error.to_string()),
        _ => Err("This command does not work on stored files directly.".to_owned()),
    }
}

/// Application options for a project folder; fonts and the PDF renderer
/// only when the command publishes.
fn application_options(root: &Path, publishing: bool) -> Result<ApplicationOptions, String> {
    let resources = resources::Resources::locate()?;
    let font = |format: &str| {
        publishing
            .then(|| resources.font_directory(format))
            .transpose()
    };
    Ok(ApplicationOptions {
        project_root: root.to_string_lossy().into_owned(),
        starter_path: resources.workspace_starter().to_string_lossy().into_owned(),
        timezone: None,
        public_dir: None,
        user_data_dir: Some(resources::user_data_dir()?),
        web_font_folder: font("web")?,
        pdf_font_folder: font("pdf")?,
        docx_font_folder: font("docx")?,
        pdf_renderer: publishing.then(resources::pdf_renderer).transpose()?,
    })
}

const fn publication_format(format: cli::PublicationFormat) -> PublicationFormat {
    match format {
        cli::PublicationFormat::Pdf => PublicationFormat::Pdf,
        cli::PublicationFormat::Docx => PublicationFormat::Docx,
        cli::PublicationFormat::Epub => PublicationFormat::Epub,
        cli::PublicationFormat::Html => PublicationFormat::Html,
        cli::PublicationFormat::Site => PublicationFormat::Site,
    }
}

fn export_request(export: &cli::ExportArgs, paths: &Paths) -> Result<ExportRequest, String> {
    let format = match export.format {
        cli::NoteFormat::Pdf => PublicationFormat::Pdf,
        cli::NoteFormat::Docx => PublicationFormat::Docx,
        cli::NoteFormat::Epub => PublicationFormat::Epub,
        cli::NoteFormat::Html => PublicationFormat::Html,
    };
    if export.profile.is_some() && export.format != cli::NoteFormat::Pdf {
        return Err("--profile applies only to PDF.".to_owned());
    }
    Ok(ExportRequest {
        format,
        note: export.note.clone(),
        output: export.out.as_deref().map(|out| paths.resolve(out)),
        linked: export.include_linked.then(|| {
            match export.link_depth.unwrap_or(cli::LinkDepth::Direct) {
                cli::LinkDepth::Direct => publication::LinkDepth::Direct,
                cli::LinkDepth::TwoLevels => publication::LinkDepth::TwoLevels,
                cli::LinkDepth::Reachable => publication::LinkDepth::Reachable,
            }
        }),
        outside: match export.outside_links {
            cli::OutsideLinks::Error => publication::OutsideLinks::Error,
            cli::OutsideLinks::TextOnly => publication::OutsideLinks::TextOnly,
        },
        profile: match export.profile {
            Some(cli::PdfProfile::Accessible) => publication::PdfProfile::Accessible,
            Some(cli::PdfProfile::Default) | None => publication::PdfProfile::Default,
        },
        theme: export.theme.clone(),
        trust: export.trust.trust_theme_sha256.clone(),
    })
}

fn list_request(kind: ItemType, list: &cli::ListArgs) -> CommandRequest {
    CommandRequest::List(ListRequest {
        kind,
        search: list.search.clone(),
        limit: list.limit,
    })
}

/// The project an application command opens (None for a clone), the
/// request, and whether it publishes.
fn request(
    command: &Command,
    paths: &Paths,
) -> Result<(Option<PathBuf>, CommandRequest, bool), String> {
    Ok(match command {
        Command::Notes(list) => (
            Some(paths.project(&list.project)?),
            list_request(ItemType::Page, list),
            false,
        ),
        Command::Export(export) => (
            Some(paths.project(&export.project)?),
            CommandRequest::Export(export_request(export, paths)?),
            true,
        ),
        Command::Publication(publication) => {
            let (project, request) = match publication {
                cli::PublicationCommand::List(list) => {
                    (&list.project, list_request(ItemType::Publication, list))
                }
                cli::PublicationCommand::Create(create) => (
                    &create.project,
                    CommandRequest::Publication(PublicationRequest::Create {
                        input: paths.resolve(&create.input),
                    }),
                ),
                cli::PublicationCommand::Inspect(inspect) => (
                    &inspect.project,
                    CommandRequest::Publication(PublicationRequest::Inspect {
                        id: inspect.id.clone(),
                    }),
                ),
                cli::PublicationCommand::Plan(plan) => (
                    &plan.project,
                    CommandRequest::Publication(PublicationRequest::Plan {
                        id: plan.id.clone(),
                        format: publication_format(plan.format),
                    }),
                ),
                cli::PublicationCommand::Generate(generate) => (
                    &generate.project,
                    CommandRequest::Publication(PublicationRequest::Generate {
                        id: generate.id.clone(),
                        format: publication_format(generate.format),
                        output: paths.resolve(&generate.output),
                        trust: generate.trust.trust_theme_sha256.clone(),
                    }),
                ),
            };
            (Some(paths.project(project)?), request, true)
        }
        Command::History(history) => (
            Some(paths.project(&history.project)?),
            CommandRequest::History(crate::versioning::model::HistoryRequest {
                item_id: history.item.clone(),
                before: history.before.clone(),
                limit: history.limit,
            }),
            false,
        ),
        Command::Restore(restore) => (
            Some(paths.project(&restore.project)?),
            CommandRequest::Restore(RestoreRequest {
                checkpoint: restore.checkpoint.clone(),
                item: restore.item.clone(),
                confirm: restore.confirm.clone(),
            }),
            false,
        ),
        Command::Sync(sync) => {
            let (project, request) = match &sync.action {
                None => (Some(&sync.project), SyncRequest::Sync),
                Some(cli::SyncAction::Status(project)) => (Some(project), SyncRequest::Status),
                Some(cli::SyncAction::Disconnect(project)) => {
                    (Some(project), SyncRequest::Disconnect)
                }
                Some(cli::SyncAction::Connect(connect)) => (
                    Some(&connect.project),
                    SyncRequest::Connect {
                        origin: connect.origin.clone(),
                        create: connect.create,
                    },
                ),
                Some(cli::SyncAction::Clone(clone)) => {
                    let destination = paths.resolve(&clone.destination);
                    project::check_length(&destination)?;
                    (
                        None,
                        SyncRequest::Clone {
                            origin: clone.origin.clone(),
                            destination,
                        },
                    )
                }
            };
            (
                project.map(|project| paths.project(project)).transpose()?,
                CommandRequest::Sync(request),
                false,
            )
        }
        _ => return Err("This command does not open a project.".to_owned()),
    })
}

/// How a list command shows its result.
#[derive(Default)]
struct Listing<'a> {
    json: bool,
    /// What is listed, as a plural: "notes".
    kind: &'static str,
    search: Option<&'a str>,
}

/// Lists as a table a writer can copy IDs from; everything else as JSON.
fn render(result: &Value, listing: &Listing<'_>) -> Result<String, serde_json::Error> {
    match (result["kind"].as_str(), &result["value"]) {
        (Some("text"), Value::String(text)) => Ok(text.clone()),
        (Some("items"), Value::Array(items)) if !listing.json => Ok(table(items, listing)),
        (_, value) => serde_json::to_string_pretty(value),
    }
}

fn table(items: &[Value], listing: &Listing<'_>) -> String {
    if items.is_empty() {
        return listing.search.map_or_else(
            || format!("No {} yet.", listing.kind),
            |search| format!("No {} match \"{search}\".", listing.kind),
        );
    }
    let mut lines = vec![format!("{:<36}  {:<10}  Title", "ID", "Changed")];
    for item in items {
        let changed = item["modifiedAt"].as_str().unwrap_or_default();
        let title = item["title"].as_str().filter(|title| !title.is_empty());
        lines.push(format!(
            "{:<36}  {:<10}  {}",
            item["id"].as_str().unwrap_or_default(),
            changed.get(..10).unwrap_or(changed),
            title.unwrap_or("Untitled"),
        ));
    }
    lines.join("\n")
}

/// Starts the application for one command and stops it again, also when
/// a signal arrives meanwhile.
async fn with_application<T, F>(
    lifecycle: &Arc<Lifecycle>,
    options: ApplicationOptions,
    work: impl FnOnce(Arc<ApplicationHandle>) -> F,
) -> (anyhow::Result<T>, bool)
where
    F: std::future::Future<Output = anyhow::Result<T>>,
{
    let application = match ApplicationHandle::new(options) {
        Ok(application) => Arc::new(application),
        Err(error) => return (Err(error), false),
    };
    // A signal stops the application, which ends a running command with the
    // shutdown error; that interruption is a clean exit.
    let stopper = {
        let application = Arc::clone(&application);
        let lifecycle = Arc::clone(lifecycle);
        tokio::spawn(async move {
            lifecycle.requested().await;
            application.stop().await
        })
    };
    let result = work(Arc::clone(&application)).await;
    lifecycle.request(false);
    let cleanup_failed = !matches!(stopper.await, Ok(Ok(())));
    (result, cleanup_failed)
}

/// Registry commands: `init` and `projects`. Each prints its message.
fn registry(
    runtime: &tokio::runtime::Runtime,
    lifecycle: &Arc<Lifecycle>,
    command: &Command,
    paths: &Paths,
) -> Result<String, String> {
    match command {
        Command::Init(args) => project::init(
            &paths.resolve(&args.folder),
            &args.folder,
            &mut |root, id| create_project(runtime, lifecycle, root, id),
        ),
        Command::Projects(cli::ProjectsCommand::List(list)) => project::list(list.json),
        Command::Projects(cli::ProjectsCommand::Default(choice)) => {
            project::set_default(&choice.project, &paths.cwd)
        }
        Command::Projects(cli::ProjectsCommand::Rename(rename)) => {
            project::rename(&rename.project, &rename.name, &paths.cwd)
        }
        _ => Err("This command does not change the project registry.".to_owned()),
    }
}

pub(super) fn run(
    runtime: &tokio::runtime::Runtime,
    lifecycle: &Arc<Lifecycle>,
    command: &Command,
) -> Outcome {
    let failed = |error: String| Outcome::done(Some(anyhow::Error::msg(error)), false);
    let paths = match Paths::new() {
        Ok(paths) => paths,
        Err(error) => return failed(error),
    };
    let listing = match command {
        Command::Init(_) | Command::Projects(_) => {
            return match registry(runtime, lifecycle, command, &paths) {
                Ok(message) => {
                    output::line(&message);
                    Outcome::done(None, false)
                }
                Err(error) => failed(error),
            };
        }
        Command::Import(_)
        | Command::Backup(_)
        | Command::ExportProject(_)
        | Command::RestoreBackup(_)
        | Command::RebuildProjections(_) => {
            // Storage commands finish their atomic work even when a signal arrives.
            return match storage(command, &paths) {
                Ok(result) => {
                    output::line(&result);
                    Outcome::done(None, false)
                }
                Err(error) => failed(error),
            };
        }
        Command::Notes(list) => Listing {
            json: list.json,
            kind: "notes",
            search: list.search.as_deref(),
        },
        Command::Publication(cli::PublicationCommand::List(list)) => Listing {
            json: list.json,
            kind: "Publications",
            search: list.search.as_deref(),
        },
        _ => Listing::default(),
    };
    let (root, request, publishing) = match request(command, &paths) {
        Ok(request) => request,
        Err(error) => return failed(error),
    };
    // A clone opens no project; its application only reaches user credentials.
    let root = root.unwrap_or_else(|| paths.cwd.clone());
    let options = match application_options(&root, publishing) {
        Ok(options) => options,
        Err(error) => return failed(error),
    };
    let (result, cleanup_failed) = runtime.block_on(with_application(
        lifecycle,
        options,
        |application| async move { application.run_command(request).await },
    ));
    let result = result.and_then(|result| {
        if let Command::Sync(cli::SyncArgs {
            action: Some(cli::SyncAction::Clone(clone)),
            ..
        }) = command
        {
            adopted(&paths.resolve(&clone.destination), clone.replace)
                .map_err(anyhow::Error::msg)?;
        }
        Ok(result)
    });
    match result.and_then(|result| Ok(render(&result, &listing)?)) {
        Ok(text) => {
            output::line(&text);
            Outcome::done(None, cleanup_failed)
        }
        Err(error) => Outcome::done(Some(error), cleanup_failed),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lists_render_as_tables_unless_json_is_asked_for() {
        let result = serde_json::json!({"kind": "items", "value": [
            {"id": "01a0e2a0-0000-7000-8000-000000000004", "title": "", "modifiedAt": "2026-11-19T10:00:00.000Z"}
        ]});
        let notes = Listing {
            kind: "notes",
            ..Listing::default()
        };
        let table = render(&result, &notes).unwrap();
        assert!(table.starts_with("ID "));
        assert!(table.ends_with("01a0e2a0-0000-7000-8000-000000000004  2026-11-19  Untitled"));
        let json = Listing {
            json: true,
            ..Listing::default()
        };
        assert!(render(&result, &json).unwrap().starts_with('['));
        let empty = serde_json::json!({"kind": "items", "value": []});
        assert_eq!(render(&empty, &notes).unwrap(), "No notes yet.");
        let searched = Listing {
            search: Some("draft"),
            ..notes
        };
        assert_eq!(
            render(&empty, &searched).unwrap(),
            "No notes match \"draft\"."
        );
        let text = serde_json::json!({"kind": "text", "value": "D:/out.pdf"});
        assert_eq!(render(&text, &Listing::default()).unwrap(), "D:/out.pdf");
    }
}
