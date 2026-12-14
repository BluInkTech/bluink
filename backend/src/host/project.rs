// SPDX-License-Identifier: MPL-2.0
// Copyright (c) 2023–2026 BluInk

//! Which project a command means. One resolver serves the server and every
//! command: no selector means the designated default project, `--project`
//! an existing project folder and `--project-name` a registered name. The
//! working directory only resolves relative paths; it never selects a
//! project. Only `bluink init` and the first interactive launch create one.

use std::path::{Component, Path, PathBuf};

use super::{cli::ProjectArg, output};
use crate::projects::{AppData, DEFAULT_NAME, Entry, Locked, Registry, State};

/// What a folder holds, as far as opening a project is concerned.
#[derive(Debug, PartialEq, Eq)]
pub(super) enum Folder {
    /// A live project database.
    Project,
    /// A portable project, which must be imported before it opens.
    Portable,
    /// Missing, or nothing that belongs to anyone else.
    Empty,
    /// Other files and no project.
    Other,
}

/// Files an OS or an interrupted project creation leaves in an empty folder.
fn ignorable(name: &str) -> bool {
    matches!(
        name,
        ".DS_Store" | "Thumbs.db" | "desktop.ini" | ".project-init.lock"
    ) || name.starts_with(".initializing-")
}

pub(super) fn inspect(root: &Path) -> std::io::Result<Folder> {
    if root.join(crate::store::DATABASE_NAME).try_exists()? {
        return Ok(Folder::Project);
    }
    if root.join("bluink.json").try_exists()? {
        return Ok(Folder::Portable);
    }
    let entries = match std::fs::read_dir(root) {
        Ok(entries) => entries,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(Folder::Empty),
        Err(error) => return Err(error),
    };
    for entry in entries {
        if !ignorable(&entry?.file_name().to_string_lossy()) {
            return Ok(Folder::Other);
        }
    }
    Ok(Folder::Empty)
}

/// An absolute path for a value typed relative to the working folder.
/// `..` is resolved lexically, so it works for folders that do not exist yet.
pub(super) fn absolute(cwd: &Path, value: &Path) -> PathBuf {
    let mut result = PathBuf::new();
    for component in cwd.join(value).components() {
        match component {
            Component::CurDir => {}
            Component::ParentDir => {
                result.pop();
            }
            component => result.push(component.as_os_str()),
        }
    }
    result
}

/// A path as a writer would type it in a shell, quoted when needed.
pub(super) fn shell(path: &Path) -> String {
    let text = path.display().to_string();
    if text.contains(char::is_whitespace) {
        format!("\"{text}\"")
    } else {
        text
    }
}

/// This project's identity, read without opening it for writing. None for a
/// folder that holds no Bluink project yet.
pub(super) fn stored_project_id(root: &Path) -> Option<String> {
    let connection = rusqlite::Connection::open_with_flags(
        root.join(crate::store::DATABASE_NAME),
        rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY,
    )
    .ok()?;
    connection
        .query_row(
            "SELECT project_uuid FROM project_state WHERE singleton=1",
            [],
            |row| row.get(0),
        )
        .ok()
}

fn portable(root: &Path) -> String {
    format!(
        "{} is a portable project folder, which opens only once imported.\n\
         Import it into a new project folder:\n  bluink import {} <new folder>",
        root.display(),
        shell(root)
    )
}

/// Why a folder could not be opened as a project, and what to type instead.
fn not_a_project(folder: &Folder, root: &Path, typed: &Path) -> String {
    if *folder == Folder::Portable {
        return portable(root);
    }
    format!(
        "There is no Bluink project in {}.\n\
         Create one there:            bluink init {}\n\
         Or open your default project: bluink",
        root.display(),
        shell(typed),
    )
}

/// Windows' path limit, which libgit2 enforces for every file in a
/// repository whatever the process manifest or system policy says.
const WINDOWS_MAX_PATH: usize = 260;
/// How deep a project's history writes below the project folder. The
/// deepest file, `history.git\refs\bluink\backup-pins\<40 hex>.lock`, is
/// 81 characters; the rest is margin for libgit2's temporary files.
const HISTORY_DEPTH: usize = 100;
/// The longest project folder path whose history Windows can hold.
const LONGEST_FOLDER: usize = WINDOWS_MAX_PATH - HISTORY_DEPTH;

/// The folder's length in UTF-16 units, as Windows counts it, when that
/// leaves too little room for the project's history.
fn excess(root: &Path, windows: bool) -> Option<usize> {
    let length = root.to_string_lossy().encode_utf16().count();
    (windows && length > LONGEST_FOLDER).then_some(length)
}

fn too_long(root: &Path, length: usize) -> String {
    format!(
        "The folder {} is {length} characters long, too long for a project on Windows.\n\
         Windows limits paths to {WINDOWS_MAX_PATH} characters and a project's history needs up to \
         {HISTORY_DEPTH} of them, so choose a folder of at most {LONGEST_FOLDER} characters.\n\
         For example:  bluink init C:\\Writing\\my-novel",
        root.display()
    )
}

/// Refuse to create a project where Windows could not hold its history.
pub(super) fn check_length(root: &Path) -> Result<(), String> {
    excess(root, cfg!(windows)).map_or(Ok(()), |length| Err(too_long(root, length)))
}

/// An existing project this deep may fail to save history; say so, but
/// still open it.
fn warn_length(root: &Path) {
    if let Some(length) = excess(root, cfg!(windows)) {
        output::notice(&format!(
            "This project's folder is {length} characters long, so Windows may refuse some of its \
             history files. Move the closed project to a folder of at most {LONGEST_FOLDER} characters."
        ));
    }
}

fn missing_registered(entry: &Entry) -> String {
    format!(
        "The project \"{}\" should be in {}, but Bluink cannot find it there.\n\
         Restore it from a backup:   bluink restore-backup <backup> <new folder>\n\
         Choose another default:     bluink projects default --project-name <name>\n\
         Or open a folder directly:  bluink --project <folder>",
        entry.name, entry.path
    )
}

/// A project to open: its folder, its registered name, and whether this
/// resolution created it.
pub(super) struct Selected {
    pub(super) root: PathBuf,
    pub(super) name: Option<String>,
    pub(super) created: bool,
}

/// Creates a project in a folder with an identity chosen in advance.
pub(super) type Creator<'a> = &'a mut dyn FnMut(&Path, uuid::Uuid) -> anyhow::Result<()>;

fn text(error: &anyhow::Error) -> String {
    format!("{error:#}")
}

fn folder_name(root: &Path) -> String {
    root.file_name().map_or_else(
        || "Project".to_owned(),
        |name| name.to_string_lossy().into_owned(),
    )
}

/// Record the intent, create the project, then mark it ready, all under the
/// registry lock so two first launches cannot race. An entry that is still
/// initializing resumes with the identity it recorded.
fn create(
    locked: &mut Locked,
    entry: Entry,
    make_default: bool,
    creator: Creator<'_>,
) -> Result<(), String> {
    let project_id = entry.project_id.clone();
    let root = PathBuf::from(&entry.path);
    check_length(&root)?;
    let uuid = uuid::Uuid::parse_str(&project_id).map_err(|error| error.to_string())?;
    locked.registry.register(entry);
    if make_default {
        locked.registry.default = Some(project_id.clone());
    }
    locked.save().map_err(|error| text(&error))?;
    creator(&root, uuid).map_err(|error| text(&error))?;
    locked
        .registry
        .mark_ready(&project_id)
        .map_err(|error| text(&error))?;
    locked.save().map_err(|error| text(&error))
}

fn new_entry(root: &Path, name: &str) -> Entry {
    Entry {
        project_id: uuid::Uuid::now_v7().to_string(),
        path: root.to_string_lossy().into_owned(),
        name: crate::projects::normalize_name(name),
        state: State::Initializing,
    }
}

fn open_entry(entry: &Entry) -> Result<Selected, String> {
    if inspect(entry.path()).map_err(|error| error.to_string())? != Folder::Project {
        return Err(missing_registered(entry));
    }
    warn_length(entry.path());
    Ok(Selected {
        root: entry.path().to_owned(),
        name: Some(entry.name.clone()),
        created: false,
    })
}

/// The registered entry for this project when it names another folder that
/// still holds the project: the device's one live copy is elsewhere.
fn registered_elsewhere<'a>(
    registry: &'a Registry,
    project_id: &str,
    root: &Path,
) -> Option<&'a Entry> {
    registry.entry(project_id).filter(|entry| {
        !crate::projects::same_path(entry.path(), root)
            && inspect(entry.path()).is_ok_and(|folder| folder == Folder::Project)
    })
}

fn second_copy(root: &Path, entry: &Entry) -> String {
    format!(
        "{} holds another copy of the project \"{}\", which this device keeps in {}.\n\
         Bluink keeps one copy of each project per device. Open that copy with:\n  bluink --project-name {}",
        root.display(),
        entry.name,
        entry.path,
        shell(Path::new(&entry.name))
    )
}

fn already_here(entry: &Entry) -> String {
    format!(
        "This device already has the project \"{}\" in {}.\n\
         Bluink keeps one copy of each project per device. To replace that copy, run the \
         command again with --replace; the current copy is renamed aside, not deleted.",
        entry.name, entry.path
    )
}

/// Rename a replaced copy's folder beside itself. Windows refuses while
/// another process holds the project's files.
fn move_aside(root: &Path) -> Result<PathBuf, String> {
    let stamp = jiff::Timestamp::now()
        .strftime("%Y%m%d-%H%M%SZ")
        .to_string();
    let mut name = root.file_name().unwrap_or_default().to_os_string();
    name.push(format!(".replaced-{stamp}"));
    let aside = root.with_file_name(name);
    std::fs::rename(root, &aside).map_err(|error| {
        format!(
            "Cannot move the current copy in {} aside: {error}\n\
             Close Bluink for that project, then try again.",
            root.display()
        )
    })?;
    Ok(aside)
}

/// The designated default project. Only an interactive launch, given a
/// creator, makes Default when there is none, or finishes one an
/// interrupted launch began.
fn default_project(creator: Option<Creator<'_>>) -> Result<Selected, String> {
    let app = AppData::locate().map_err(|error| text(&error))?;
    let mut locked = app.lock().map_err(|error| text(&error))?;
    let default = locked.registry.default.clone();
    let entry = match &default {
        Some(project_id) => Some(locked.registry.entry(project_id).cloned().ok_or_else(|| {
            "Bluink's project registry names a default project it does not list. \
             Choose one with: bluink projects default --project <folder>"
                .to_owned()
        })?),
        None => None,
    };
    match (entry, creator) {
        (Some(entry), _) if entry.state == State::Ready => open_entry(&entry),
        (Some(entry), Some(creator)) => {
            let root = entry.path().to_owned();
            let name = entry.name.clone();
            create(&mut locked, entry, true, creator)?;
            Ok(Selected {
                root,
                name: Some(name),
                created: true,
            })
        }
        (Some(_), None) => Err(
            "Your default project was not finished being created. Start Bluink with `bluink` to finish it."
                .to_owned(),
        ),
        (None, Some(creator)) => {
            let mut entry = new_entry(Path::new(""), DEFAULT_NAME);
            let root = locked.app().managed_path(&entry.project_id);
            entry.path = root.to_string_lossy().into_owned();
            // The data folder is the OS's choice, so point at one the
            // writer can choose instead; nothing is recorded.
            if let Some(length) = excess(&root, cfg!(windows)) {
                return Err(format!(
                    "{}\nYour default project would live in Bluink's data folder, so create \
                     one in a shorter folder instead; the first project you create becomes your default.",
                    too_long(&root, length)
                ));
            }
            create(&mut locked, entry, true, creator)?;
            Ok(Selected {
                root,
                name: Some(DEFAULT_NAME.to_owned()),
                created: true,
            })
        }
        (None, None) => Err(
            "There is no default project yet.\n\
             Create it by starting Bluink:  bluink\n\
             Or choose a project folder:    --project <folder>"
                .to_owned(),
        ),
    }
}

/// Resolve the project a command or server means. `creator` is given only
/// for an interactive launch, the one case allowed to create Default.
pub(super) fn select(
    argument: &ProjectArg,
    cwd: &Path,
    creator: Option<Creator<'_>>,
) -> Result<Selected, String> {
    if let Some(typed) = argument.project.as_deref() {
        if typed.as_os_str().is_empty() {
            return Err("Give a project folder after --project.".to_owned());
        }
        let root = absolute(cwd, typed);
        let folder = inspect(&root).map_err(|error| error.to_string())?;
        if folder != Folder::Project {
            return Err(not_a_project(&folder, &root, typed));
        }
        warn_length(&root);
        // An explicit folder needs no registry entry; a damaged registry
        // must not stop it from opening.
        let registry = AppData::locate().and_then(|app| app.read()).ok();
        let registry = registry.as_ref();
        if let Some(entry) = registry
            .zip(stored_project_id(&root))
            .and_then(|(registry, project_id)| registered_elsewhere(registry, &project_id, &root))
        {
            output::notice(&format!(
                "{}\nOpening it anyway; don't sync both copies.",
                second_copy(&root, entry)
            ));
        }
        let name = registry
            .and_then(|registry| registry.find_path(&root))
            .map(|entry| entry.name.clone());
        return Ok(Selected {
            root,
            name,
            created: false,
        });
    }
    if let Some(name) = argument.project_name.as_deref() {
        let registry = AppData::locate()
            .and_then(|app| app.read())
            .map_err(|error| text(&error))?;
        let entry = registry.find_name(name).map_err(|error| text(&error))?;
        if entry.state != State::Ready {
            return Err(format!(
                "The project \"{}\" was not finished being created. Finish it with: bluink init {}",
                entry.name,
                shell(entry.path())
            ));
        }
        return open_entry(entry);
    }
    let selected = default_project(creator)?;
    if selected.root != cwd && inspect(cwd).is_ok_and(|folder| folder == Folder::Project) {
        output::notice("This folder holds a Bluink project; open it with: bluink -P .");
    }
    Ok(selected)
}

/// `bluink init`: create a project in a folder and register it. It becomes
/// the default only when there is none yet.
pub(super) fn init(root: &Path, typed: &Path, creator: Creator<'_>) -> Result<String, String> {
    let app = AppData::locate().map_err(|error| text(&error))?;
    let mut locked = app.lock().map_err(|error| text(&error))?;
    let open = format!("bluink -P {}", shell(typed));
    // An interrupted init resumes the identity it recorded.
    let unfinished = locked
        .registry
        .find_path(root)
        .filter(|entry| entry.state == State::Initializing)
        .cloned();
    let entry = if let Some(entry) = unfinished {
        entry
    } else {
        match inspect(root).map_err(|error| error.to_string())? {
            Folder::Project => {
                return Err(format!(
                    "There is already a Bluink project in {}.\nOpen it in your browser:\n  {open}",
                    root.display()
                ));
            }
            Folder::Portable => return Err(portable(root)),
            Folder::Empty | Folder::Other => {}
        }
        new_entry(root, &folder_name(root))
    };
    let make_default = locked.registry.default.is_none();
    create(&mut locked, entry, make_default, creator)?;
    let mut message = format!(
        "Created a Bluink project in {}\n\nOpen it in your browser:\n  {open}",
        root.display()
    );
    if make_default {
        message.push_str("\n\nIt is also your default project, so `bluink` alone opens it.");
    }
    Ok(message)
}

/// Refuse early when an import or restore would bring in a second copy of a
/// project this device already holds, unless the writer asked to replace it.
pub(super) fn check_incoming(project_id: &str, root: &Path, replace: bool) -> Result<(), String> {
    if replace {
        return Ok(());
    }
    let registry = AppData::locate()
        .and_then(|app| app.read())
        .map_err(|error| text(&error))?;
    registered_elsewhere(&registry, project_id, root)
        .map_or(Ok(()), |entry| Err(already_here(entry)))
}

/// Register a project that import, restore or clone just created. A copy
/// already registered elsewhere is replaced only on request, by renaming its
/// folder aside; the project keeps its name and default designation. Returns
/// what happened, or an error after which the caller discards the new folder.
pub(super) fn adopt(root: &Path, replace: bool) -> Result<String, String> {
    let app = AppData::locate().map_err(|error| text(&error))?;
    let mut locked = app.lock().map_err(|error| text(&error))?;
    let project_id = stored_project_id(root)
        .ok_or_else(|| format!("Cannot read the new project in {}.", root.display()))?;
    let previous = locked.registry.entry(&project_id).cloned();
    let message = match &previous {
        Some(entry) if crate::projects::same_path(entry.path(), root) => String::new(),
        Some(entry) if registered_elsewhere(&locked.registry, &project_id, root).is_some() => {
            if !replace {
                return Err(already_here(entry));
            }
            let aside = move_aside(entry.path())?;
            format!(
                "Replaced this device's copy of \"{}\"; the previous copy is kept in {}.",
                entry.name,
                aside.display()
            )
        }
        Some(entry) => format!(
            "\"{}\" is now registered in this folder; its previous folder is gone.",
            entry.name
        ),
        None => String::new(),
    };
    let name = previous.map_or_else(|| folder_name(root), |entry| entry.name);
    locked.registry.register(Entry {
        project_id: project_id.clone(),
        path: root.to_string_lossy().into_owned(),
        name: name.clone(),
        state: State::Ready,
    });
    let make_default = locked.registry.default.is_none();
    if make_default {
        locked.registry.default = Some(project_id);
    }
    locked.save().map_err(|error| text(&error))?;
    Ok(if !message.is_empty() {
        message
    } else if make_default {
        format!("Registered as \"{name}\", your default project.")
    } else {
        format!("Registered as \"{name}\".")
    })
}

/// The registered project a `projects` action means: a folder, a name, or
/// with neither, the default. An unregistered project folder is registered,
/// or relinked when its registered folder is gone; a second copy is refused.
fn target(locked: &mut Locked, argument: &ProjectArg, cwd: &Path) -> Result<String, String> {
    if let Some(typed) = argument.project.as_deref() {
        let root = absolute(cwd, typed);
        if let Some(entry) = locked.registry.find_path(&root) {
            return Ok(entry.project_id.clone());
        }
        let folder = inspect(&root).map_err(|error| error.to_string())?;
        if folder != Folder::Project {
            return Err(not_a_project(&folder, &root, typed));
        }
        let project_id = stored_project_id(&root)
            .ok_or_else(|| format!("Cannot read the project in {}.", root.display()))?;
        if let Some(entry) = registered_elsewhere(&locked.registry, &project_id, &root) {
            return Err(format!(
                "{}\nTo use this copy instead, move or rename that folder first.",
                second_copy(&root, entry)
            ));
        }
        let name = locked
            .registry
            .entry(&project_id)
            .map_or_else(|| folder_name(&root), |entry| entry.name.clone());
        locked.registry.register(Entry {
            project_id: project_id.clone(),
            path: root.to_string_lossy().into_owned(),
            name,
            state: State::Ready,
        });
        return Ok(project_id);
    }
    if let Some(name) = argument.project_name.as_deref() {
        return locked
            .registry
            .find_name(name)
            .map(|entry| entry.project_id.clone())
            .map_err(|error| text(&error));
    }
    locked
        .registry
        .default
        .clone()
        .ok_or_else(|| "There is no default project yet. Start Bluink with `bluink`.".to_owned())
}

pub(super) fn set_default(argument: &ProjectArg, cwd: &Path) -> Result<String, String> {
    let app = AppData::locate().map_err(|error| text(&error))?;
    let mut locked = app.lock().map_err(|error| text(&error))?;
    let project_id = target(&mut locked, argument, cwd)?;
    let entry = locked
        .registry
        .entry(&project_id)
        .cloned()
        .ok_or("That project is not registered.")?;
    if entry.state != State::Ready {
        return Err(format!(
            "The project \"{}\" was not finished being created.",
            entry.name
        ));
    }
    locked.registry.default = Some(project_id);
    locked.save().map_err(|error| text(&error))?;
    Ok(format!(
        "Your default project is now \"{}\" in {}.",
        entry.name, entry.path
    ))
}

pub(super) fn rename(argument: &ProjectArg, name: &str, cwd: &Path) -> Result<String, String> {
    let app = AppData::locate().map_err(|error| text(&error))?;
    let mut locked = app.lock().map_err(|error| text(&error))?;
    let project_id = target(&mut locked, argument, cwd)?;
    locked
        .registry
        .rename(&project_id, name)
        .map_err(|error| text(&error))?;
    locked.save().map_err(|error| text(&error))?;
    Ok(format!(
        "Renamed the project to \"{}\".",
        crate::projects::normalize_name(name)
    ))
}

/// Registered projects as a table, or JSON.
pub(super) fn list(json: bool) -> Result<String, String> {
    let registry = AppData::locate()
        .and_then(|app| app.read())
        .map_err(|error| text(&error))?;
    let rows: Vec<_> = registry
        .projects
        .iter()
        .map(|entry| {
            let status = match (entry.state, inspect(entry.path())) {
                (State::Initializing, _) => "unfinished",
                (State::Ready, Ok(Folder::Project)) => "ready",
                _ => "missing",
            };
            (
                registry.default.as_deref() == Some(entry.project_id.as_str()),
                entry,
                status,
            )
        })
        .collect();
    if json {
        let value: Vec<_> = rows
            .iter()
            .map(|(default, entry, status)| {
                serde_json::json!({
                    "name": entry.name, "path": entry.path, "projectId": entry.project_id,
                    "default": default, "status": status,
                })
            })
            .collect();
        return serde_json::to_string_pretty(&value).map_err(|error| error.to_string());
    }
    if rows.is_empty() {
        return Ok(
            "No projects yet. Start Bluink with `bluink` to create your default project."
                .to_owned(),
        );
    }
    let width = rows
        .iter()
        .map(|(_, entry, _)| entry.name.chars().count())
        .max()
        .unwrap_or(0)
        .max(4);
    let mut lines = vec![format!("  {:<width$}  {:<10}  Folder", "Name", "Status")];
    for (default, entry, status) in rows {
        lines.push(format!(
            "{} {:<width$}  {:<10}  {}",
            if default { '*' } else { ' ' },
            entry.name,
            status,
            entry.path
        ));
    }
    lines.push(String::new());
    lines.push("* your default project".to_owned());
    Ok(lines.join("\n"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn folders_are_projects_portable_empty_or_other() {
        let directory = tempfile::tempdir().unwrap();
        let root = directory.path();
        assert_eq!(inspect(&root.join("missing")).unwrap(), Folder::Empty);
        assert_eq!(inspect(root).unwrap(), Folder::Empty);
        std::fs::write(root.join("desktop.ini"), "").unwrap();
        std::fs::create_dir(root.join(".initializing-1")).unwrap();
        assert_eq!(inspect(root).unwrap(), Folder::Empty);
        std::fs::write(root.join("todo.txt"), "milk").unwrap();
        assert_eq!(inspect(root).unwrap(), Folder::Other);
        std::fs::write(root.join("bluink.json"), "{}").unwrap();
        assert_eq!(inspect(root).unwrap(), Folder::Portable);
        std::fs::write(root.join(crate::store::DATABASE_NAME), "").unwrap();
        assert_eq!(inspect(root).unwrap(), Folder::Project);
    }

    #[test]
    fn relative_values_resolve_lexically_from_the_working_folder() {
        let cwd = std::env::current_dir().unwrap();
        let resolved = absolute(&cwd, Path::new("a/../b/./c"));
        assert!(resolved.is_absolute());
        assert!(resolved.ends_with("b/c"));
    }

    #[test]
    fn folders_too_long_for_windows_history_are_refused_there_only() {
        let fits = PathBuf::from(format!("C:\\{}", "a".repeat(LONGEST_FOLDER - 3)));
        assert_eq!(
            fits.to_string_lossy().encode_utf16().count(),
            LONGEST_FOLDER
        );
        assert_eq!(excess(&fits, true), None);
        let long = fits.join("b");
        assert_eq!(excess(&long, true), Some(LONGEST_FOLDER + 2));
        assert_eq!(excess(&long, false), None);
        let message = too_long(&long, LONGEST_FOLDER + 2);
        assert!(message.contains("at most 160 characters"), "{message}");
        assert!(
            message.contains("bluink init C:\\Writing\\my-novel"),
            "{message}"
        );
        // Windows counts UTF-16 units, so astral characters count twice.
        let emoji = PathBuf::from("\u{1F4DA}".repeat(LONGEST_FOLDER / 2 + 1));
        assert!(excess(&emoji, true).is_some());
    }

    #[test]
    fn explicit_folders_open_only_existing_projects() {
        let directory = tempfile::tempdir().unwrap();
        let select_folder = |folder: &str| {
            select(
                &ProjectArg {
                    project: Some(PathBuf::from(folder)),
                    project_name: None,
                },
                directory.path(),
                None,
            )
        };
        let empty = select_folder("my notes").err().unwrap();
        assert!(empty.contains("bluink init \"my notes\""), "{empty}");
        assert!(!directory.path().join("my notes").exists());
        std::fs::create_dir(directory.path().join("portable")).unwrap();
        std::fs::write(directory.path().join("portable/bluink.json"), "{}").unwrap();
        assert!(
            select_folder("portable")
                .err()
                .unwrap()
                .contains("bluink import")
        );
        assert!(
            select_folder("")
                .err()
                .unwrap()
                .contains("Give a project folder")
        );
    }
}
