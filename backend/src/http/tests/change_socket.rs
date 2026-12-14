// SPDX-License-Identifier: MPL-2.0
// Copyright (c) 2023–2026 BluInk

use super::support::*;
use futures_util::StreamExt;
use std::time::Duration;
use tokio::net::TcpStream;
use tokio_tungstenite::tungstenite::{Message, client::IntoClientRequest, http::header};

type Socket = tokio_tungstenite::WebSocketStream<TcpStream>;

async fn connect(address: std::net::SocketAddr, origin: &str) -> Result<Socket, String> {
    let mut request = format!("ws://{address}/api/changes/socket")
        .into_client_request()
        .unwrap();
    request
        .headers_mut()
        .insert(header::ORIGIN, origin.parse().unwrap());
    let stream = TcpStream::connect(address).await.unwrap();
    tokio_tungstenite::client_async(request, stream)
        .await
        .map(|(socket, _)| socket)
        .map_err(|error| error.to_string())
}

async fn next_head(socket: &mut Socket) -> serde_json::Value {
    loop {
        let message = tokio::time::timeout(Duration::from_secs(5), socket.next())
            .await
            .expect("a wake-up arrives")
            .unwrap()
            .unwrap();
        if let Message::Text(text) = message {
            return serde_json::from_str(&text).unwrap();
        }
    }
}

#[test]
fn the_change_socket_sends_the_head_and_wakes_on_each_commit() {
    let f = Fixture::new(false);
    let address = f.runtime.block_on(f.app.start_http(Some(0))).unwrap();
    let baseline = f.call("read_changes", serde_json::json!({}))["cursor"].clone();
    let mut socket = f
        .runtime
        .block_on(connect(address, &format!("http://{address}")))
        .unwrap();
    assert_eq!(f.runtime.block_on(next_head(&mut socket)), baseline);
    f.page("Pushed", "A change another window made.");
    let woken = f.runtime.block_on(next_head(&mut socket));
    let current = f.call("read_changes", serde_json::json!({}))["cursor"].clone();
    assert_eq!(woken["epoch"], baseline["epoch"]);
    assert_eq!(woken, current);
    // A burst ends on its newest head, at most one message per coalescing
    // window: bounded by how long the burst took, not by how many commits.
    let store = f.app.inner.database().unwrap();
    let started = std::time::Instant::now();
    for _ in 0..20 {
        store
            .write(|transaction| {
                crate::store::changes::publish(
                    transaction,
                    &std::collections::BTreeSet::from([crate::store::changes::ChangeDomain::Items]),
                    &[],
                )
            })
            .unwrap();
    }
    drop(store);
    let last = f.call("read_changes", serde_json::json!({}))["cursor"].clone();
    let mut messages: u128 = 0;
    f.runtime.block_on(async {
        loop {
            messages += 1;
            if next_head(&mut socket).await == last {
                break;
            }
        }
    });
    let windows = started.elapsed().as_millis() / crate::http::change_socket::COALESCE.as_millis();
    assert!(
        messages <= windows + 2,
        "{messages} messages for twenty commits in {windows} windows"
    );
    f.runtime.block_on(f.app.stop_http()).unwrap();
    let closed = f.runtime.block_on(async {
        tokio::time::timeout(Duration::from_secs(5), async {
            loop {
                match socket.next().await {
                    Some(Ok(Message::Close(_)) | Err(_)) | None => return true,
                    Some(Ok(_)) => {}
                }
            }
        })
        .await
    });
    assert_eq!(closed, Ok(true), "stopping the server closes its sockets");
}

#[test]
fn only_loopback_pages_open_the_change_socket() {
    let f = Fixture::new(false);
    let address = f.runtime.block_on(f.app.start_http(Some(0))).unwrap();
    let refused = f
        .runtime
        .block_on(connect(address, "https://evil.example"))
        .err()
        .unwrap();
    assert!(refused.contains("403"), "{refused}");
    assert!(
        f.runtime
            .block_on(connect(address, "http://localhost:5174"))
            .is_ok()
    );
    f.runtime.block_on(f.app.stop()).unwrap();
}
