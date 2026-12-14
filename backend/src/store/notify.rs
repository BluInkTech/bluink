// SPDX-License-Identifier: MPL-2.0
// Copyright (c) 2023–2026 BluInk

//! Wake-ups for change-feed subscribers. They say only that a newer committed
//! generation exists; subscribers read it through `read_changes`, whose durable
//! cursor owns correctness, so a missed or merged wake-up loses nothing.

use std::path::Path;
use std::sync::Arc;
use std::thread::{self, JoinHandle};
use std::time::Duration;

use crossbeam_channel::{RecvTimeoutError, Sender, bounded};
use rusqlite::{Connection, OpenFlags};
use tokio::sync::watch;

use super::Result;
use super::changes::{self, ChangeCursor};

/// How often another process's commits are noticed. Commits through this
/// process's writer are published at once.
const MONITOR_INTERVAL: Duration = Duration::from_secs(1);

pub(super) struct Notifier {
    head: Arc<watch::Sender<ChangeCursor>>,
    stop: Option<Sender<()>>,
    monitor: Option<JoinHandle<()>>,
}

impl Notifier {
    pub(super) fn start(path: &Path, head: ChangeCursor) -> Result<Self> {
        let head = Arc::new(watch::Sender::new(head));
        let (stop, stopped) = bounded::<()>(0);
        let monitor = {
            let head = Arc::clone(&head);
            let path = path.to_owned();
            thread::Builder::new()
                .name("bluink-change-monitor".to_owned())
                .spawn(move || monitor(&path, &head, &stopped))?
        };
        Ok(Self {
            head,
            stop: Some(stop),
            monitor: Some(monitor),
        })
    }

    /// The writer's handle: it publishes after each commit.
    pub(super) fn publisher(&self) -> Arc<watch::Sender<ChangeCursor>> {
        Arc::clone(&self.head)
    }

    pub(super) fn subscribe(&self) -> watch::Receiver<ChangeCursor> {
        self.head.subscribe()
    }
}

impl Drop for Notifier {
    fn drop(&mut self) {
        drop(self.stop.take());
        if let Some(monitor) = self.monitor.take()
            && monitor.join().is_err()
        {
            tracing::error!("Change monitor terminated unexpectedly");
        }
    }
}

/// Subscribers see only the newest head; a burst of commits between two reads
/// of the channel arrives as one value.
pub(super) fn publish(sender: &watch::Sender<ChangeCursor>, head: ChangeCursor) {
    sender.send_if_modified(|current| {
        let changed = *current != head;
        if changed {
            *current = head;
        }
        changed
    });
}

/// A CLI command such as `bluink sync` or `bluink restore` writes the same
/// database from another process. While anyone listens, `PRAGMA data_version`
/// on a private connection notices such commits without reading any table.
fn monitor(
    path: &Path,
    head: &watch::Sender<ChangeCursor>,
    stopped: &crossbeam_channel::Receiver<()>,
) {
    let mut connection = None;
    let mut seen = None;
    while stopped.recv_timeout(MONITOR_INTERVAL) == Err(RecvTimeoutError::Timeout) {
        if head.receiver_count() == 0 {
            // Hold no file handle while nobody listens.
            connection = None;
            seen = None;
            continue;
        }
        if let Err(error) = check(path, &mut connection, &mut seen, head) {
            tracing::debug!(operation = "changes.monitor", %error, "Change monitor check failed");
            connection = None;
            seen = None;
        }
    }
}

fn check(
    path: &Path,
    connection: &mut Option<Connection>,
    seen: &mut Option<i64>,
    head: &watch::Sender<ChangeCursor>,
) -> Result<()> {
    let connection = if let Some(connection) = connection {
        connection
    } else {
        let opened = Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_ONLY)?;
        opened.busy_timeout(MONITOR_INTERVAL)?;
        connection.insert(opened)
    };
    let version: i64 = connection.query_row("PRAGMA data_version", [], |row| row.get(0))?;
    if *seen != Some(version) {
        publish(head, changes::head(connection)?);
        *seen = Some(version);
    }
    Ok(())
}
