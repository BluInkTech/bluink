// SPDX-License-Identifier: MPL-2.0
// Copyright (c) 2023–2026 BluInk

//! The device-local registry of projects and the managed folder that holds
//! them. A device holds one live copy of each project, so the project UUID
//! identifies the copy. The registry names the default project, so starting
//! Bluink never depends on the working directory. It is not synced.
//!
//! Every change happens under an OS lock beside the registry and is published
//! atomically. A new managed project is first recorded as an initialization
//! intent with its chosen identities, so an interrupted first launch resumes
//! the same project rather than creating a second one. Never acquire the
//! registry lock while holding a project's SQLite writer.

use std::path::{Path, PathBuf};

use anyhow::{Context, Result, anyhow, bail};
use serde::{Deserialize, Serialize};
use unicode_normalization::UnicodeNormalization;

/// The name the first managed project gets.
pub(crate) const DEFAULT_NAME: &str = "Default";
const VERSION: u32 = 1;

/// The application-data folder that holds the registry and managed projects.
#[derive(Clone, Debug)]
pub(crate) struct AppData {
    root: PathBuf,
}

fn variable(name: &str) -> Option<PathBuf> {
    std::env::var_os(name)
        .filter(|value| !value.is_empty())
        .map(PathBuf::from)
}

impl AppData {
    /// Non-roaming application data: `%LOCALAPPDATA%\Bluink` on Windows,
    /// `~/Library/Application Support/Bluink` on macOS, and
    /// `$XDG_DATA_HOME/bluink` or `~/.local/share/bluink` elsewhere.
    pub(crate) fn locate() -> Result<Self> {
        let root = if cfg!(windows) {
            variable("LOCALAPPDATA")
                .context("Cannot locate your local application data folder (LOCALAPPDATA).")?
                .join("Bluink")
        } else if cfg!(target_os = "macos") {
            variable("HOME")
                .context("Cannot locate your home folder.")?
                .join("Library/Application Support/Bluink")
        } else {
            variable("XDG_DATA_HOME")
                .filter(|path| path.is_absolute())
                .or_else(|| variable("HOME").map(|home| home.join(".local/share")))
                .context("Cannot locate your home folder.")?
                .join("bluink")
        };
        Ok(Self { root })
    }

    #[cfg(test)]
    pub(crate) fn at(root: &Path) -> Self {
        Self {
            root: root.to_owned(),
        }
    }

    /// Where a managed project lives.
    pub(crate) fn managed_path(&self, project_id: &str) -> PathBuf {
        self.root.join("projects").join(project_id)
    }

    fn registry_path(&self) -> PathBuf {
        self.root.join("registry.json")
    }

    /// Lock the registry for one complete change, such as creating Default.
    pub(crate) fn lock(&self) -> Result<Locked> {
        let file = crate::store::io::lock_file(&self.root.join("registry.lock"))?;
        let registry = self.read()?;
        Ok(Locked {
            app: self.clone(),
            registry,
            _file: file,
        })
    }

    /// The registry as last published; an empty one before the first launch.
    pub(crate) fn read(&self) -> Result<Registry> {
        let path = self.registry_path();
        let bytes = match std::fs::read(&path) {
            Ok(bytes) => bytes,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                return Ok(Registry::default());
            }
            Err(error) => return Err(error).context(path.display().to_string()),
        };
        let registry: Registry = serde_json::from_slice(&bytes)
            .ok()
            .filter(|registry: &Registry| registry.version == VERSION)
            .ok_or_else(|| {
                anyhow!(
                    "Bluink's project registry at {} is damaged, so Bluink cannot tell which project is your default.\n\
                     Open a project folder directly with --project <folder>, or move the registry aside to start again.",
                    path.display()
                )
            })?;
        Ok(registry)
    }
}

/// The registry, held under its lock until dropped.
pub(crate) struct Locked {
    app: AppData,
    pub(crate) registry: Registry,
    _file: std::fs::File,
}

impl Locked {
    pub(crate) fn save(&self) -> Result<()> {
        crate::store::io::write_json_atomic(&self.app.registry_path(), &self.registry)
    }

    pub(crate) const fn app(&self) -> &AppData {
        &self.app
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum State {
    /// Identities are chosen; the project may not be complete yet.
    Initializing,
    Ready,
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct Entry {
    pub(crate) project_id: String,
    pub(crate) path: String,
    pub(crate) name: String,
    pub(crate) state: State,
}

impl Entry {
    pub(crate) fn path(&self) -> &Path {
        Path::new(&self.path)
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct Registry {
    version: u32,
    /// The default project's UUID.
    pub(crate) default: Option<String>,
    pub(crate) projects: Vec<Entry>,
}

impl Default for Registry {
    fn default() -> Self {
        Self {
            version: VERSION,
            default: None,
            projects: Vec::new(),
        }
    }
}

/// Names compare after trimming and NFC normalization, case-sensitively.
pub(crate) fn normalize_name(name: &str) -> String {
    name.trim().nfc().collect()
}

/// Paths compare as absolute paths; Windows paths ignore case.
pub(crate) fn same_path(left: &Path, right: &Path) -> bool {
    let key = |path: &Path| {
        let text = std::path::absolute(path)
            .unwrap_or_else(|_| path.to_owned())
            .to_string_lossy()
            .trim_end_matches(['/', '\\'])
            .to_owned();
        if cfg!(windows) {
            text.to_lowercase()
        } else {
            text
        }
    };
    key(left) == key(right)
}

impl Registry {
    pub(crate) fn entry(&self, project_id: &str) -> Option<&Entry> {
        self.projects
            .iter()
            .find(|entry| entry.project_id == project_id)
    }

    fn entry_mut(&mut self, project_id: &str) -> Option<&mut Entry> {
        self.projects
            .iter_mut()
            .find(|entry| entry.project_id == project_id)
    }

    pub(crate) fn find_path(&self, path: &Path) -> Option<&Entry> {
        self.projects
            .iter()
            .find(|entry| same_path(entry.path(), path))
    }

    /// The one registered copy with this name. Unknown and ambiguous names
    /// fail without choosing; an ambiguous one lists every match.
    pub(crate) fn find_name(&self, name: &str) -> Result<&Entry> {
        let wanted = normalize_name(name);
        if wanted.is_empty() {
            bail!("Give a project name.");
        }
        let matches: Vec<_> = self
            .projects
            .iter()
            .filter(|entry| normalize_name(&entry.name) == wanted)
            .collect();
        match matches.as_slice() {
            [] => bail!(
                "No project is named \"{wanted}\". See your projects with: bluink projects list"
            ),
            [entry] => Ok(entry),
            many => {
                let listed: Vec<_> = many
                    .iter()
                    .map(|entry| {
                        format!(
                            "  {}  {}  {}",
                            entry.name,
                            entry.project_id.get(..8).unwrap_or_default(),
                            entry.path
                        )
                    })
                    .collect();
                bail!(
                    "More than one project is named \"{wanted}\":\n{}\nUse --project <folder>, or rename one with: bluink projects rename",
                    listed.join("\n")
                )
            }
        }
    }

    /// Add a project, or update the same project's path, name and state.
    pub(crate) fn register(&mut self, entry: Entry) {
        if let Some(existing) = self.entry_mut(&entry.project_id) {
            *existing = entry;
        } else {
            self.projects.push(entry);
        }
    }

    pub(crate) fn mark_ready(&mut self, project_id: &str) -> Result<()> {
        self.entry_mut(project_id)
            .context("The project being created is no longer registered.")?
            .state = State::Ready;
        Ok(())
    }

    pub(crate) fn rename(&mut self, project_id: &str, name: &str) -> Result<()> {
        let name = normalize_name(name);
        if name.is_empty() {
            bail!("Give the project a name.");
        }
        self.entry_mut(project_id)
            .context("That project is not registered.")?
            .name = name;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(project: &str, name: &str, path: &str) -> Entry {
        Entry {
            project_id: project.to_owned(),
            path: path.to_owned(),
            name: name.to_owned(),
            state: State::Ready,
        }
    }

    #[test]
    fn a_missing_registry_is_empty_and_a_damaged_one_is_never_replaced() {
        let directory = tempfile::tempdir().unwrap();
        let app = AppData::at(directory.path());
        assert_eq!(app.read().unwrap(), Registry::default());
        let mut locked = app.lock().unwrap();
        locked.registry.register(entry("a", "Default", "/a"));
        locked.registry.default = Some("a".to_owned());
        locked.save().unwrap();
        drop(locked);
        let registry = app.read().unwrap();
        assert_eq!(registry.entry("a").unwrap().name, "Default");
        assert_eq!(registry.default, Some("a".to_owned()));
        std::fs::write(directory.path().join("registry.json"), "{not json").unwrap();
        let error = app.read().unwrap_err().to_string();
        assert!(
            error.contains("damaged") && error.contains("--project"),
            "{error}"
        );
        assert!(app.lock().is_err());
        assert_eq!(
            std::fs::read_to_string(directory.path().join("registry.json")).unwrap(),
            "{not json"
        );
    }

    #[test]
    fn names_match_after_trimming_and_nfc_but_keep_case() {
        let mut registry = Registry::default();
        registry.register(entry("a", "Caf\u{e9}", "/a"));
        assert_eq!(
            registry.find_name("  Cafe\u{301} ").unwrap().project_id,
            "a"
        );
        assert!(registry.find_name("Café ").is_ok());
        assert!(registry.find_name("café").is_err());
        assert!(registry.find_name("CAFÉ").is_err());
        assert!(registry.find_name(" ").is_err());
        registry.register(entry("b", "Café", "/b"));
        let error = registry.find_name("Café").unwrap_err().to_string();
        assert!(error.contains("/a") && error.contains("/b"), "{error}");
        registry.rename("b", " Notes ").unwrap();
        assert_eq!(registry.find_name("Notes").unwrap().project_id, "b");
        assert!(registry.rename("b", "  ").is_err());
    }

    #[test]
    fn registering_the_same_copy_updates_it_and_intents_become_ready() {
        let mut registry = Registry::default();
        let mut first = entry("a", "Default", "/a");
        first.state = State::Initializing;
        registry.register(first);
        registry.register(entry("a", "Default", "/moved"));
        assert_eq!(registry.projects.len(), 1);
        assert!(registry.find_path(Path::new("/moved")).is_some());
        registry.projects[0].state = State::Initializing;
        registry.mark_ready("a").unwrap();
        assert_eq!(registry.projects[0].state, State::Ready);
        assert!(registry.mark_ready("missing").is_err());
    }

    #[test]
    fn managed_projects_live_under_their_project_uuid() {
        let app = AppData::at(Path::new("/data"));
        assert!(
            app.managed_path("p")
                .ends_with(Path::new("projects").join("p"))
        );
    }
}
