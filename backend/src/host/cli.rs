// SPDX-License-Identifier: MPL-2.0
// Copyright (c) 2023–2026 BluInk

//! Command-line grammar and help. Commands, options and their help text are
//! the user-facing contract; clap parses them into typed values.

use std::fmt::Write as _;
use std::path::PathBuf;

use clap::{Args, CommandFactory, FromArgMatches, Parser, Subcommand, ValueEnum};

const ABOUT: &str = "Bluink is a local writing and publishing workspace.\n\
Run it without a command to open your default project in your browser.";

/// Top-level commands by what a writer is doing. Every visible command
/// appears in exactly one group; a test keeps this complete.
const GROUPS: &[(&str, &[&str])] = &[
    ("Get started", &["server", "init", "projects", "notes"]),
    ("Publish", &["export", "publication"]),
    ("History and sync", &["history", "restore", "sync"]),
    (
        "Backups and copies",
        &["backup", "restore-backup", "export-project", "import"],
    ),
];

const EXAMPLES: &str =
    "  bluink                                 Open your default project, creating it the first time
  bluink notes                           List its notes and their IDs
  bluink export pdf <NOTE_ID> -o note.pdf
  bluink init my-novel                   Create another project in ./my-novel
  bluink --project-name my-novel         Open it by name

Run 'bluink <command> --help' for a command's options.";

#[derive(Parser)]
#[command(
    name = "bluink",
    about = ABOUT,
    disable_help_subcommand = true,
    disable_version_flag = true,
    args_conflicts_with_subcommands = true,
    subcommand_value_name = "COMMAND"
)]
pub(super) struct Cli {
    #[command(subcommand)]
    pub(super) command: Option<Command>,
    /// Without a command, Bluink opens a project in the browser.
    #[command(flatten)]
    pub(super) server: ServerArgs,
    /// Show the version
    #[arg(short = 'v', long, action = clap::ArgAction::Version)]
    version: Option<bool>,
}

#[derive(Subcommand)]
pub(super) enum Command {
    /// Open a project in your browser (the default command)
    Server(ServerArgs),
    /// Create a new project in a folder
    #[command(
        after_help = "Examples:\n  bluink init my-novel        Create a project in ./my-novel\n  bluink init .               Create one in this folder\n\nThe first project you create becomes your default."
    )]
    Init(InitArgs),
    /// List your projects, choose the default, or rename one
    #[command(subcommand)]
    Projects(ProjectsCommand),
    /// List notes with their IDs, most recently changed first
    #[command(
        after_help = "Examples:\n  bluink notes\n  bluink notes \"chapter one\" --limit 5\n  bluink notes --json"
    )]
    Notes(ListArgs),
    /// Export one note as a PDF, Word, EPUB or HTML file
    #[command(
        after_help = "Examples:\n  bluink export pdf <NOTE_ID> -o note.pdf\n  bluink export html <NOTE_ID> --include-linked -o site\n  bluink export docx <NOTE_ID> --check\n\nFind note IDs with 'bluink notes'."
    )]
    Export(ExportArgs),
    /// List, create, inspect, plan or generate a Publication
    #[command(subcommand)]
    Publication(PublicationCommand),
    /// List project checkpoints, newest first
    History(HistoryArgs),
    /// Preview restoring a checkpoint, then apply it with the preview's token
    #[command(
        after_help = "Examples:\n  bluink restore <CHECKPOINT> --item <NOTE_ID>\n  bluink restore <CHECKPOINT> --item <NOTE_ID> --confirm <REVIEW_TOKEN>\n\nWithout --item, the whole project is restored. Find checkpoints with 'bluink history'."
    )]
    Restore(RestoreArgs),
    /// Sync with your Git destination, or set one up
    #[command(
        args_conflicts_with_subcommands = true,
        subcommand_value_name = "ACTION",
        after_help = "Examples:\n  bluink sync connect D:\\Shared\\writing.git --create\n  bluink sync\n  bluink sync status\n  bluink sync clone https://example.com/writing.git second-copy"
    )]
    Sync(SyncArgs),
    /// Create a full backup of the database, local history and attachments
    Backup(BackupArgs),
    /// Restore a full backup into a new project folder
    RestoreBackup(RestoreBackupArgs),
    /// Export saved records, settings and attachments as a portable folder
    ExportProject(ExportProjectArgs),
    /// Create a project from a portable folder or Git repository
    Import(ImportArgs),
    /// Rebuild search and query indexes from saved project data
    #[command(hide = true)]
    RebuildProjections(ProjectArg),
    /// Print this executable's embedded build identity as JSON
    #[command(hide = true)]
    BuildInfo,
}

#[derive(Args, Default)]
pub(super) struct ProjectArg {
    /// Project folder [default: your default project]
    #[arg(
        short = 'P',
        long,
        value_name = "FOLDER",
        conflicts_with = "project_name"
    )]
    pub(super) project: Option<PathBuf>,
    /// Registered project name, instead of a folder
    #[arg(long, value_name = "NAME", value_parser = clap::builder::NonEmptyStringValueParser::new())]
    pub(super) project_name: Option<String>,
}

#[derive(Subcommand)]
#[command(subcommand_value_name = "ACTION")]
pub(super) enum ProjectsCommand {
    /// List the projects on this device; * marks the default
    List(ProjectsListArgs),
    /// Make a project the default that `bluink` opens
    #[command(
        after_help = "Examples:\n  bluink projects default --project-name my-novel\n  bluink projects default -P D:\\Writing\\novel"
    )]
    Default(ProjectsDefaultArgs),
    /// Rename a project [default: your default project]
    Rename(ProjectsRenameArgs),
}

#[derive(Args)]
pub(super) struct ProjectsListArgs {
    /// Print JSON instead of a table
    #[arg(long)]
    pub(super) json: bool,
}

#[derive(Args)]
#[command(group(clap::ArgGroup::new("selector").required(true).args(["project", "project_name"])))]
pub(super) struct ProjectsDefaultArgs {
    #[command(flatten)]
    pub(super) project: ProjectArg,
}

#[derive(Args)]
pub(super) struct ProjectsRenameArgs {
    /// The project's new name
    #[arg(value_name = "NEW_NAME", value_parser = clap::builder::NonEmptyStringValueParser::new())]
    pub(super) name: String,
    #[command(flatten)]
    pub(super) project: ProjectArg,
}

#[derive(Args, Default)]
pub(super) struct ServerArgs {
    #[command(flatten)]
    pub(super) project: ProjectArg,
    /// Port to listen on
    #[arg(short = 'p', long, value_name = "PORT", default_value_t = 9000)]
    pub(super) port: u16,
    /// Don't open Bluink in your browser when it's ready
    #[arg(long)]
    pub(super) no_open: bool,
    /// Open this address instead of Bluink's own when it's ready, such as a
    /// development frontend that sends its requests to this server
    #[arg(long, value_name = "URL", value_parser = web_address)]
    pub(super) open_url: Option<String>,
    /// Plain output for scripts: no banner or colour, and no browser
    #[arg(long)]
    pub(super) plain: bool,
}

/// An http or https address, as the browser launcher accepts.
fn web_address(value: &str) -> Result<String, String> {
    let address = url::Url::parse(value).map_err(|error| error.to_string())?;
    if !matches!(address.scheme(), "http" | "https") {
        return Err("Use an http or https address.".to_owned());
    }
    Ok(address.to_string())
}

#[derive(Args)]
pub(super) struct InitArgs {
    /// Folder for the new project; use . for this folder
    #[arg(value_name = "FOLDER")]
    pub(super) folder: PathBuf,
}

#[derive(Args)]
pub(super) struct ListArgs {
    #[command(flatten)]
    pub(super) project: ProjectArg,
    /// Only items containing these words
    #[arg(value_name = "SEARCH")]
    pub(super) search: Option<String>,
    /// Most items to list
    #[arg(long, value_name = "COUNT", default_value_t = 50,
        value_parser = clap::value_parser!(u32).range(1..=10_000))]
    pub(super) limit: u32,
    /// Print JSON instead of a table
    #[arg(long)]
    pub(super) json: bool,
}

#[derive(Clone, Copy, PartialEq, Eq, ValueEnum)]
pub(super) enum NoteFormat {
    Pdf,
    Docx,
    Epub,
    Html,
}

#[derive(Clone, Copy, ValueEnum)]
pub(super) enum PublicationFormat {
    Pdf,
    Docx,
    Epub,
    Html,
    Site,
}

#[derive(Clone, Copy, ValueEnum)]
pub(super) enum LinkDepth {
    /// The note and the notes it links to
    Direct,
    /// Also the notes those notes link to
    TwoLevels,
    /// Every note reachable through links
    Reachable,
}

#[derive(Clone, Copy, ValueEnum)]
pub(super) enum OutsideLinks {
    /// Stop when a link points outside the export
    Error,
    /// Keep such links as plain text
    TextOnly,
}

#[derive(Clone, Copy, ValueEnum)]
pub(super) enum PdfProfile {
    Default,
    /// Tagged PDF/UA-1
    Accessible,
}

#[derive(Args)]
pub(super) struct TrustArg {
    /// Exact reviewed hash of a project theme package that runs code
    #[arg(long, value_name = "SHA256", value_parser = theme_hash)]
    pub(super) trust_theme_sha256: Option<String>,
}

fn theme_hash(value: &str) -> Result<String, String> {
    if crate::application::commands::is_theme_hash(value) {
        Ok(value.to_owned())
    } else {
        Err("expected 64 lowercase hexadecimal characters".to_owned())
    }
}

#[derive(Args)]
pub(super) struct ExportArgs {
    /// Output format
    #[arg(value_enum, value_name = "FORMAT")]
    pub(super) format: NoteFormat,
    /// The note to export
    #[arg(value_name = "NOTE_ID")]
    pub(super) note: String,
    #[command(flatten)]
    pub(super) project: ProjectArg,
    /// New output file (or site folder with html --include-linked)
    #[arg(
        short = 'o',
        long,
        value_name = "PATH",
        required_unless_present = "check"
    )]
    pub(super) out: Option<PathBuf>,
    /// Validate and print the plan without writing a file
    #[arg(long, conflicts_with = "out")]
    pub(super) check: bool,
    /// Also export the notes it links to; HTML becomes a website
    #[arg(long)]
    pub(super) include_linked: bool,
    /// How far --include-linked follows links [default: direct]
    #[arg(long, value_enum, value_name = "DEPTH", requires = "include_linked")]
    pub(super) link_depth: Option<LinkDepth>,
    /// What to do with links to notes outside the export
    #[arg(long, value_enum, value_name = "MODE", default_value_t = OutsideLinks::Error)]
    pub(super) outside_links: OutsideLinks,
    /// PDF profile [default: default]
    #[arg(long, value_enum, value_name = "PROFILE")]
    pub(super) profile: Option<PdfProfile>,
    /// Publication theme ID
    #[arg(long, value_name = "THEME_ID", default_value = "classic")]
    pub(super) theme: String,
    #[command(flatten)]
    pub(super) trust: TrustArg,
}

#[derive(Subcommand)]
#[command(subcommand_value_name = "ACTION")]
pub(super) enum PublicationCommand {
    /// List Publications with their IDs
    List(ListArgs),
    /// Create a Publication from a JSON file and print its ID
    Create(PublicationCreateArgs),
    /// Print a Publication's saved definition as JSON
    Inspect(PublicationIdArgs),
    /// Check a Publication and print what generation would produce
    Plan(PublicationPlanArgs),
    /// Generate a Publication as a file or website
    #[command(
        after_help = "Example:\n  bluink publication generate <PUBLICATION_ID> --format pdf -o book.pdf\n\nFind publication IDs with 'bluink publication list'."
    )]
    Generate(PublicationGenerateArgs),
}

#[derive(Args)]
pub(super) struct PublicationCreateArgs {
    /// JSON file with a title, optional description and content object
    #[arg(value_name = "FILE")]
    pub(super) input: PathBuf,
    #[command(flatten)]
    pub(super) project: ProjectArg,
}

#[derive(Args)]
pub(super) struct PublicationIdArgs {
    #[arg(value_name = "PUBLICATION_ID")]
    pub(super) id: String,
    #[command(flatten)]
    pub(super) project: ProjectArg,
}

#[derive(Args)]
pub(super) struct PublicationPlanArgs {
    #[arg(value_name = "PUBLICATION_ID")]
    pub(super) id: String,
    /// Output format
    #[arg(long, value_enum, value_name = "FORMAT")]
    pub(super) format: PublicationFormat,
    #[command(flatten)]
    pub(super) project: ProjectArg,
}

#[derive(Args)]
pub(super) struct PublicationGenerateArgs {
    #[arg(value_name = "PUBLICATION_ID")]
    pub(super) id: String,
    /// Output format
    #[arg(long, value_enum, value_name = "FORMAT")]
    pub(super) format: PublicationFormat,
    /// New output file, or folder for a site
    #[arg(short = 'o', long, value_name = "PATH")]
    pub(super) output: PathBuf,
    #[command(flatten)]
    pub(super) project: ProjectArg,
    #[command(flatten)]
    pub(super) trust: TrustArg,
}

#[derive(Args)]
pub(super) struct HistoryArgs {
    #[command(flatten)]
    pub(super) project: ProjectArg,
    /// Only checkpoints that changed this note or other item
    #[arg(long, value_name = "ITEM_ID")]
    pub(super) item: Option<String>,
    /// Continue after this checkpoint, for the next page
    #[arg(long, value_name = "CHECKPOINT")]
    pub(super) before: Option<String>,
    /// Most checkpoints to list
    #[arg(long, value_name = "COUNT")]
    pub(super) limit: Option<usize>,
}

#[derive(Args)]
pub(super) struct RestoreArgs {
    /// Checkpoint ID from 'bluink history'
    #[arg(value_name = "CHECKPOINT")]
    pub(super) checkpoint: String,
    #[command(flatten)]
    pub(super) project: ProjectArg,
    /// Restore only this note or other item
    #[arg(long, value_name = "ITEM_ID")]
    pub(super) item: Option<String>,
    /// Apply the restore you previewed, using its reviewToken
    #[arg(long, value_name = "REVIEW_TOKEN")]
    pub(super) confirm: Option<String>,
}

#[derive(Args)]
pub(super) struct SyncArgs {
    #[command(subcommand)]
    pub(super) action: Option<SyncAction>,
    #[command(flatten)]
    pub(super) project: ProjectArg,
}

#[derive(Subcommand)]
pub(super) enum SyncAction {
    /// Show sync state without syncing
    Status(ProjectArg),
    /// Connect a destination: an absolute local repository path, SSH address or HTTPS URL
    Connect(SyncConnectArgs),
    /// Disconnect the destination, keeping local history
    Disconnect(ProjectArg),
    /// Copy a project from a destination into a new folder
    Clone(SyncCloneArgs),
}

#[derive(Args)]
pub(super) struct SyncConnectArgs {
    #[arg(value_name = "ORIGIN")]
    pub(super) origin: String,
    /// Create an empty local bare repository at ORIGIN first
    #[arg(long)]
    pub(super) create: bool,
    #[command(flatten)]
    pub(super) project: ProjectArg,
}

#[derive(Args)]
pub(super) struct SyncCloneArgs {
    /// Absolute local repository path, SSH address or HTTPS URL
    #[arg(value_name = "ORIGIN")]
    pub(super) origin: String,
    /// New project folder
    #[arg(value_name = "DESTINATION")]
    pub(super) destination: PathBuf,
    /// Replace this device's copy of the same project; the old copy is renamed aside
    #[arg(long)]
    pub(super) replace: bool,
}

#[derive(Args)]
pub(super) struct BackupArgs {
    /// New folder for the backup
    #[arg(value_name = "DESTINATION")]
    pub(super) destination: PathBuf,
    #[command(flatten)]
    pub(super) project: ProjectArg,
}

#[derive(Args)]
pub(super) struct RestoreBackupArgs {
    /// Backup folder made by 'bluink backup'
    #[arg(value_name = "BACKUP")]
    pub(super) source: PathBuf,
    /// New project folder
    #[arg(value_name = "DESTINATION")]
    pub(super) destination: PathBuf,
    /// Replace this device's copy of the same project; the old copy is renamed aside
    #[arg(long)]
    pub(super) replace: bool,
}

#[derive(Args)]
pub(super) struct ExportProjectArgs {
    /// New folder for the portable project
    #[arg(value_name = "DESTINATION")]
    pub(super) destination: PathBuf,
    #[command(flatten)]
    pub(super) project: ProjectArg,
}

#[derive(Args)]
pub(super) struct ImportArgs {
    /// Portable project folder, or a Git repository with --git
    #[arg(value_name = "SOURCE")]
    pub(super) source: PathBuf,
    /// New project folder
    #[arg(value_name = "DESTINATION")]
    pub(super) destination: PathBuf,
    /// Read SOURCE as a Git repository and keep its history
    #[arg(long)]
    pub(super) git: bool,
    /// Replace this device's copy of the same project; the old copy is renamed aside
    #[arg(long)]
    pub(super) replace: bool,
}

/// The top-level help lists commands in [`GROUPS`] rather than one flat list.
fn command(version: &str) -> clap::Command {
    let mut command = Cli::command().version(format!("v{version}"));
    let header = command.get_styles().get_header().render();
    let reset = command.get_styles().get_header().render_reset();
    let mut template = String::from("{about-with-newline}\n{usage-heading} {usage}\n");
    for (heading, names) in GROUPS {
        let _ = write!(template, "\n{header}{heading}:{reset}\n");
        for name in *names {
            let about = command
                .find_subcommand(name)
                .and_then(clap::Command::get_about)
                .map(ToString::to_string)
                .unwrap_or_default();
            let _ = writeln!(template, "  {name:<16}{about}");
        }
    }
    let _ = write!(
        template,
        "\n{header}Options:{reset}\n{{options}}\n\n{header}Examples:{reset}\n{EXAMPLES}"
    );
    command = command.help_template(template);
    command
}

/// Parsed arguments, or clap's error, help or version output to print.
pub(super) fn parse(arguments: &[String], version: &str) -> Result<Cli, clap::Error> {
    let mut command = command(version);
    let matches = command.try_get_matches_from_mut(
        std::iter::once("bluink".to_owned()).chain(arguments.iter().cloned()),
    )?;
    Cli::from_arg_matches(&matches).map_err(|error| error.format(&mut command))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(arguments: &[&str]) -> Result<Cli, clap::Error> {
        parse(
            &arguments
                .iter()
                .map(|value| (*value).to_owned())
                .collect::<Vec<_>>(),
            "1.0.0",
        )
    }

    fn error(arguments: &[&str]) -> String {
        run(arguments)
            .err()
            .map(|error| error.to_string())
            .unwrap_or_default()
    }

    #[test]
    fn the_definition_is_consistent() {
        command("1.0.0").debug_assert();
    }

    #[test]
    fn every_visible_command_is_in_exactly_one_help_group() {
        let command = Cli::command();
        let mut grouped: Vec<_> = GROUPS
            .iter()
            .flat_map(|(_, names)| *names)
            .copied()
            .collect();
        grouped.sort_unstable();
        let mut visible: Vec<_> = command
            .get_subcommands()
            .filter(|command| !command.is_hide_set())
            .map(clap::Command::get_name)
            .collect();
        visible.sort_unstable();
        assert_eq!(grouped, visible);
    }

    #[test]
    fn no_arguments_open_the_default_project_on_the_default_port() {
        let cli = run(&[]).unwrap();
        assert!(cli.command.is_none());
        assert_eq!(cli.server.port, 9000);
        assert!(cli.server.project.project.is_none());
        let cli = run(&["-P", "notes", "--port", "0", "--no-open"]).unwrap();
        assert!(cli.command.is_none());
        assert_eq!(cli.server.project.project, Some(PathBuf::from("notes")));
        assert_eq!(cli.server.port, 0);
        assert!(cli.server.no_open);
        assert!(cli.server.open_url.is_none());
    }

    #[test]
    fn open_url_takes_only_web_addresses() {
        let cli = run(&["--open-url", "http://localhost:5174"]).unwrap();
        assert_eq!(
            cli.server.open_url.as_deref(),
            Some("http://localhost:5174/")
        );
        assert!(run(&["--open-url", "file:///etc/passwd"]).is_err());
        assert!(run(&["--open-url", "not an address"]).is_err());
    }

    #[test]
    fn help_and_version_are_reported_as_displays() {
        assert_eq!(
            run(&["--version"]).err().unwrap().kind(),
            clap::error::ErrorKind::DisplayVersion
        );
        assert_eq!(run(&["-v"]).err().unwrap().to_string(), "bluink v1.0.0\n");
        let help = run(&["--help"]).err().unwrap();
        assert_eq!(help.kind(), clap::error::ErrorKind::DisplayHelp);
        let text = help.to_string();
        for heading in ["Get started:", "Publish:", "Options:", "Examples:"] {
            assert!(text.contains(heading), "{text}");
        }
        assert!(!text.contains("build-info"));
        assert!(
            run(&["export", "--help"])
                .err()
                .unwrap()
                .to_string()
                .contains("--trust-theme-sha256 <SHA256>")
        );
    }

    #[test]
    fn typed_options_reject_bad_values_before_any_project_opens() {
        assert!(error(&["sever"]).contains("similar"));
        assert!(error(&["--port", "70000"]).contains("70000"));
        assert!(error(&["export", "pdf", "id"]).contains("--out"));
        assert!(error(&["export", "rtf", "id", "--check"]).contains("possible values"));
        assert!(
            error(&["export", "pdf", "id", "--check", "-o", "x.pdf"]).contains("cannot be used")
        );
        assert!(
            error(&[
                "export",
                "pdf",
                "id",
                "--check",
                "--link-depth",
                "reachable"
            ])
            .contains("--include-linked")
        );
        assert!(
            error(&[
                "export",
                "pdf",
                "id",
                "--check",
                "--trust-theme-sha256",
                "ABC"
            ])
            .contains("64 lowercase")
        );
        assert!(error(&["publication", "generate", "id", "--format", "pdf"]).contains("--output"));
        assert!(error(&["sync", "-P", "x", "status"]).contains("cannot be used"));
        assert!(error(&["notes", "--limit", "0"]).contains("1..=10000"));
        // A name and a folder never combine, and neither may be blank.
        assert!(error(&["-P", "x", "--project-name", "y"]).contains("cannot be used"));
        assert!(error(&["notes", "--project-name", ""]).contains("--project-name"));
        assert!(error(&["projects", "default"]).contains("required"));
        assert!(error(&["init"]).contains("<FOLDER>"));
        assert!(matches!(
            run(&["projects", "rename", "Novel"]).unwrap().command,
            Some(Command::Projects(ProjectsCommand::Rename(_)))
        ));
    }

    #[test]
    fn commands_take_their_main_values_as_positionals() {
        let Some(Command::Export(export)) = run(&[
            "export",
            "html",
            "abc",
            "--include-linked",
            "--link-depth",
            "two-levels",
            "-o",
            "site",
        ])
        .unwrap()
        .command
        else {
            panic!("expected export");
        };
        assert!(export.format == NoteFormat::Html && export.note == "abc");
        assert!(matches!(export.link_depth, Some(LinkDepth::TwoLevels)));
        assert!(matches!(
            run(&["sync", "connect", "D:/writing.git", "--create"])
                .unwrap()
                .command,
            Some(Command::Sync(SyncArgs {
                action: Some(SyncAction::Connect(SyncConnectArgs { create: true, .. })),
                ..
            }))
        ));
        assert!(matches!(
            run(&["sync"]).unwrap().command,
            Some(Command::Sync(SyncArgs { action: None, .. }))
        ));
        assert!(matches!(
            run(&["build-info"]).unwrap().command,
            Some(Command::BuildInfo)
        ));
    }
}
