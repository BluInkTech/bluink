// SPDX-License-Identifier: MPL-2.0
// Copyright (c) 2023–2026 BluInk

mod banner;
mod model;
mod style;
mod system;
mod terminal;

use std::io::IsTerminal;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, Weak};
use std::thread::JoinHandle;
use std::time::Instant;

use crossbeam_channel::{Sender, bounded};

use crate::application::Application;
use crate::diagnostics::DiagnosticEvent;
use crate::host::session::ApplicationHandle;

static SESSION: Mutex<Option<Weak<Core>>> = Mutex::new(None);
// Serialize constructors without blocking diagnostics on the session registry.
// Workers and stop never acquire this gate.
static START: Mutex<()> = Mutex::new(());

pub(crate) struct ConsoleOptions {
    pub(crate) cli_version: String,
    pub(crate) mode: Option<String>,
    /// This launch created the project.
    pub(crate) new_project: bool,
    /// The project's registered name, shown instead of its folder name.
    pub(crate) project_name: Option<String>,
    /// Where the browser opens when it is not Bluink's own address, such as a
    /// development frontend.
    pub(crate) open_url: Option<String>,
}

struct Core {
    options: ConsoleOptions,
    /// Whether a person is at the terminal. Decided once, before any thread
    /// reads stdin: on Windows, inspecting a stdin pipe blocks while another
    /// thread has a read pending on it.
    interactive: bool,
    events: Sender<DiagnosticEvent>,
    application: Mutex<Option<Weak<Application>>>,
    /// Kept apart from the application, which a startup failure drops before
    /// the console reports it.
    project: Mutex<String>,
    address: Mutex<Option<String>>,
    stop_requested: AtomicBool,
    errors: AtomicU64,
    warnings: AtomicU64,
    dropped: AtomicU64,
    rss: AtomicU64,
    started: Instant,
    worker: Mutex<Option<JoinHandle<std::io::Result<()>>>>,
    failure: Mutex<Option<String>>,
}

fn session() -> Option<Arc<Core>> {
    SESSION
        .lock()
        .ok()?
        .as_ref()?
        .upgrade()
        .filter(|core| !core.stop_requested.load(Ordering::Acquire))
}

pub(crate) fn admitted(event: &DiagnosticEvent) {
    if let Some(core) = session() {
        core.admit(event);
    }
}

impl Core {
    fn admit(&self, event: &DiagnosticEvent) {
        match event.level.as_str() {
            "error" => {
                self.errors.fetch_add(1, Ordering::Relaxed);
            }
            "warn" => {
                self.warnings.fetch_add(1, Ordering::Relaxed);
            }
            _ => {}
        }
    }
}

pub(crate) fn dropped() {
    if let Some(core) = session() {
        core.dropped.fetch_add(1, Ordering::Relaxed);
    }
}

/// Returning true suppresses direct stderr writes while a renderer owns it.
pub(crate) fn deliver(event: &DiagnosticEvent) -> bool {
    let Some(core) = session() else {
        return false;
    };
    core.deliver(event);
    true
}

pub(crate) fn http_listening(application: &Arc<Application>, url: &str) {
    if let Some(core) = session()
        && core
            .application
            .lock()
            .ok()
            .and_then(|current| current.as_ref().and_then(Weak::upgrade))
            .is_some_and(|current| Arc::ptr_eq(&current, application))
        && let Ok(mut address) = core.address.lock()
    {
        *address = Some(url.to_owned());
    }
}

impl Core {
    fn deliver(&self, event: &DiagnosticEvent) {
        if self.events.try_send(event.clone()).is_err() {
            self.dropped.fetch_add(1, Ordering::Relaxed);
        }
    }

    fn status(&self) -> model::Status {
        let application = self
            .application
            .lock()
            .ok()
            .and_then(|current| current.as_ref().and_then(Weak::upgrade));
        let project = self
            .project
            .lock()
            .map(|project| project.clone())
            .unwrap_or_default();
        application.map_or_else(
            || model::Status {
                project: project.clone(),
                ..Default::default()
            },
            |application| {
                application.status().map_or_else(
                    |_| model::Status {
                        project: project.clone(),
                        failed: true,
                        phase: "Status unavailable".to_owned(),
                        ..Default::default()
                    },
                    |status| model::Status::from_value(project.clone(), &status),
                )
            },
        )
    }

    fn address(&self) -> Option<String> {
        self.address.lock().ok().and_then(|address| address.clone())
    }
}

/// One process-wide terminal owner.
pub(crate) struct BluinkConsole {
    core: Arc<Core>,
    stop: tokio::sync::Mutex<()>,
}

impl BluinkConsole {
    pub(crate) fn new(options: ConsoleOptions) -> anyhow::Result<Self> {
        if !matches!(options.mode.as_deref(), None | Some("auto" | "plain")) {
            return Err(anyhow::Error::msg("Console mode must be auto or plain."));
        }
        let (events, incoming) = bounded(1_024);
        let core = Arc::new(Core {
            interactive: interactive(&options),
            options,
            events,
            application: Mutex::new(None),
            project: Mutex::new(String::new()),
            address: Mutex::new(None),
            stop_requested: AtomicBool::new(false),
            errors: AtomicU64::new(0),
            warnings: AtomicU64::new(0),
            dropped: AtomicU64::new(0),
            rss: AtomicU64::new(0),
            started: Instant::now(),
            worker: Mutex::new(None),
            failure: Mutex::new(None),
        });
        let startup = START.lock().map_err(|error| anyhow::anyhow!("{error}"))?;
        let current = SESSION
            .lock()
            .map_err(|error| anyhow::anyhow!("{error}"))?
            .as_ref()
            .and_then(Weak::upgrade);
        if current.is_some() {
            return Err(anyhow::Error::msg("A console session is already active."));
        }
        let owner = Arc::clone(&core);
        let worker = std::thread::Builder::new()
            .name("bluink-console".to_owned())
            .spawn(move || {
                let result = terminal::run(&owner, &incoming);
                owner.stop_requested.store(true, Ordering::Release);
                result
            })?;
        *core
            .worker
            .lock()
            .map_err(|error| anyhow::anyhow!("{error}"))? = Some(worker);
        *SESSION.lock().map_err(|error| anyhow::anyhow!("{error}"))? = Some(Arc::downgrade(&core));
        drop(startup);
        Ok(Self {
            core,
            stop: tokio::sync::Mutex::new(()),
        })
    }

    /// Whether a person is at the terminal: Bluink shows its banner and opens
    /// the browser. Otherwise a script or supervisor reads plain output.
    pub(crate) fn interactive(&self) -> bool {
        self.core.interactive
    }

    pub(crate) fn attach_application(&self, application: &ApplicationHandle) -> anyhow::Result<()> {
        *self
            .core
            .application
            .lock()
            .map_err(|error| anyhow::anyhow!("{error}"))? =
            Some(Arc::downgrade(&application.inner));
        *self
            .core
            .project
            .lock()
            .map_err(|error| anyhow::anyhow!("{error}"))? =
            application.inner.project_root().display().to_string();
        Ok(())
    }

    /// Zero means the sample is unavailable.
    pub(crate) fn update_rss(&self, rss_bytes: Option<u64>) {
        self.core
            .rss
            .store(rss_bytes.unwrap_or(0), Ordering::Relaxed);
    }

    pub(crate) async fn stop(&self) -> anyhow::Result<()> {
        let _stop = self.stop.lock().await;
        self.core.stop_requested.store(true, Ordering::Release);
        let (worker, ownership_result) = {
            let (mut owned, result) = crate::application::error::recover_for_cleanup(
                self.core.worker.lock(),
                "Console worker",
            );
            (owned.take(), result)
        };
        let joined = if let Some(worker) = worker {
            tokio::task::spawn_blocking(move || {
                worker
                    .join()
                    .map_err(|_| "Console worker panicked".to_owned())
                    .and_then(|result| result.map_err(|error| error.to_string()))
            })
            .await
            .map_err(|error| error.to_string())
            .and_then(std::convert::identity)
        } else {
            Ok(())
        };
        let (mut failure, failure_result) = crate::application::error::recover_for_cleanup(
            self.core.failure.lock(),
            "Console failure",
        );
        if let Err(error) = joined {
            *failure = Some(error);
        }
        let recorded = failure.clone().map_or(Ok(()), Err);
        drop(failure);
        let (mut current, registry_result) =
            crate::application::error::recover_for_cleanup(SESSION.lock(), "Console session");
        if current
            .as_ref()
            .and_then(Weak::upgrade)
            .is_some_and(|core| Arc::ptr_eq(&core, &self.core))
        {
            current.take();
        }
        drop(current);
        ownership_result.and(failure_result).and(registry_result)?;
        recorded.map_err(anyhow::Error::msg)
    }
}

impl Drop for BluinkConsole {
    fn drop(&mut self) {
        self.core.stop_requested.store(true, Ordering::Release);
    }
}

fn interactive(options: &ConsoleOptions) -> bool {
    options.mode.as_deref() != Some("plain")
        && std::io::stdin().is_terminal()
        && std::io::stderr().is_terminal()
        && std::io::stdout().is_terminal()
        && !std::env::var("CI")
            .is_ok_and(|value| !value.is_empty() && !matches!(value.as_str(), "0" | "false"))
        && std::env::var("TERM").as_deref() != Ok("dumb")
}

#[cfg(test)]
mod tests {
    use super::*;

    pub(super) fn fixture() -> Arc<Core> {
        let (events, _) = bounded(1);
        Arc::new(Core {
            interactive: false,
            options: ConsoleOptions {
                cli_version: "26.10.1-alpha".to_owned(),
                mode: Some("plain".to_owned()),
                new_project: false,
                project_name: None,
                open_url: None,
            },
            events,
            application: Mutex::new(None),
            project: Mutex::new(String::new()),
            address: Mutex::new(None),
            stop_requested: AtomicBool::new(false),
            errors: AtomicU64::new(0),
            warnings: AtomicU64::new(0),
            dropped: AtomicU64::new(0),
            rss: AtomicU64::new(184 * 1_048_576),
            started: Instant::now(),
            worker: Mutex::new(None),
            failure: Mutex::new(None),
        })
    }

    #[test]
    fn counts_precede_bounded_delivery() {
        let mut core = fixture();
        let (events, incoming) = bounded(1);
        Arc::get_mut(&mut core).unwrap().events = events;
        for _ in 0..1_100 {
            let event = DiagnosticEvent {
                timestamp_ms: 1,
                level: "error".to_owned(),
                target: "bluink.fixture".to_owned(),
                name: None,
                message: None,
                fields: std::collections::BTreeMap::new(),
                spans: Vec::new(),
                duration_ms: None,
                detail: None,
            };
            core.admit(&event);
            core.deliver(&event);
        }
        assert_eq!(core.errors.load(Ordering::Relaxed), 1_100);
        assert_eq!(core.dropped.load(Ordering::Relaxed), 1_099);
        assert_eq!(incoming.len(), 1);
    }

    #[test]
    fn rss_records_bytes_and_allows_unavailable() {
        let console = BluinkConsole {
            core: fixture(),
            stop: tokio::sync::Mutex::new(()),
        };
        console.update_rss(Some(1_048_576));
        assert_eq!(console.core.rss.load(Ordering::Relaxed), 1_048_576);
        console.update_rss(None);
        assert_eq!(console.core.rss.load(Ordering::Relaxed), 0);
    }

    #[test]
    fn poisoned_worker_ownership_still_joins_console_worker() {
        let core = fixture();
        let (finished, completion) = crossbeam_channel::bounded(1);
        let worker_core = Arc::clone(&core);
        *core.worker.lock().unwrap() = Some(std::thread::spawn(move || {
            while !worker_core.stop_requested.load(Ordering::Acquire) {
                std::thread::yield_now();
            }
            finished.send(()).unwrap();
            Ok(())
        }));
        std::thread::scope(|scope| {
            let core = &core;
            assert!(
                scope
                    .spawn(move || {
                        let _guard = core.worker.lock().unwrap();
                        panic!("Injected console ownership failure");
                    })
                    .join()
                    .is_err()
            );
        });
        let console = BluinkConsole {
            core,
            stop: tokio::sync::Mutex::new(()),
        };
        let runtime = tokio::runtime::Builder::new_current_thread()
            .build()
            .unwrap();
        assert!(
            runtime
                .block_on(console.stop())
                .unwrap_err()
                .to_string()
                .contains("poisoned")
        );
        completion.try_recv().unwrap();
        assert!(runtime.block_on(console.stop()).is_err());
    }
}
