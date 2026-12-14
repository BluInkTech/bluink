// SPDX-License-Identifier: MPL-2.0
// Copyright (c) 2023–2026 BluInk

//! Change-feed wake-ups for browser windows. The socket carries only the
//! newest committed head, `{epoch, generation}`, when it opens and after each
//! new generation; a window reads the changes themselves through
//! `read_changes`, whose durable cursor owns correctness. It accepts no
//! commands: every write stays on a typed RPC.
//!
//! A WebSocket, not a held request: the listener speaks HTTP/1.1, where a
//! browser keeps about six connections per host, and one held response per
//! window would soon stall every RPC. A WebSocket does not count against them.

use std::time::Duration;

use axum::Extension;
use axum::extract::State;
use axum::extract::ws::{CloseFrame, Message, WebSocket, WebSocketUpgrade, close_code};
use axum::response::Response;
use tokio::sync::watch;
use tokio::time::{Instant, MissedTickBehavior};

use super::{HttpState, trace};
use crate::store::changes::ChangeCursor;

/// Commits closer together than this arrive as one message.
pub(super) const COALESCE: Duration = Duration::from_millis(50);
/// Browsers answer a ping with a pong, so a silent peer is a dead one.
const HEARTBEAT: Duration = Duration::from_secs(20);
const SILENCE: Duration = Duration::from_secs(50);

pub(super) async fn serve(
    State(state): State<HttpState>,
    Extension(record): Extension<trace::Record>,
    upgrade: WebSocketUpgrade,
) -> Response {
    let subscription = super::worker(&state, record.clone(), |application| {
        application.subscribe_changes()
    })
    .await;
    match subscription {
        Ok(head) => {
            let closing = state.closing.clone();
            upgrade.on_upgrade(move |socket| notify(socket, head, closing))
        }
        Err(error) => super::error_response(&record, error),
    }
}

async fn notify(
    mut socket: WebSocket,
    mut head: watch::Receiver<ChangeCursor>,
    mut closing: watch::Receiver<bool>,
) {
    let current = head.borrow_and_update().clone();
    if send(&mut socket, &current).await.is_err() {
        return;
    }
    let mut sent = Instant::now();
    let mut last_heard = Instant::now();
    let mut heartbeat = tokio::time::interval_at(Instant::now() + HEARTBEAT, HEARTBEAT);
    heartbeat.set_missed_tick_behavior(MissedTickBehavior::Delay);
    loop {
        tokio::select! {
            changed = head.changed() => {
                // The project closed; the window reconnects to whatever opens next.
                if changed.is_err() {
                    break;
                }
                tokio::time::sleep_until(sent + COALESCE).await;
                let current = head.borrow_and_update().clone();
                if send(&mut socket, &current).await.is_err() {
                    return;
                }
                sent = Instant::now();
            }
            message = socket.recv() => match message {
                Some(Ok(Message::Close(_)) | Err(_)) | None => return,
                Some(Ok(_)) => last_heard = Instant::now(),
            },
            _ = heartbeat.tick() => {
                if last_heard.elapsed() > SILENCE
                    || socket.send(Message::Ping(axum::body::Bytes::new())).await.is_err()
                {
                    return;
                }
            }
            () = stopped(&mut closing) => {
                let _ = socket
                    .send(Message::Close(Some(CloseFrame {
                        code: close_code::AWAY,
                        reason: "Bluink is stopping".into(),
                    })))
                    .await;
                return;
            }
        }
    }
    let _ = socket
        .send(Message::Close(Some(CloseFrame {
            code: close_code::AWAY,
            reason: "The project closed".into(),
        })))
        .await;
}

async fn send(socket: &mut WebSocket, head: &ChangeCursor) -> Result<(), axum::Error> {
    let text = serde_json::to_string(head).map_err(axum::Error::new)?;
    socket.send(Message::Text(text.into())).await
}

/// Resolves when the server stops, or is gone.
async fn stopped(closing: &mut watch::Receiver<bool>) {
    loop {
        let stopping = *closing.borrow_and_update();
        if stopping || closing.changed().await.is_err() {
            return;
        }
    }
}
