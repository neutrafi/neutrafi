//! Clients that stall, flood or never read must not hold the server up.
#![allow(
    clippy::unwrap_used,
    clippy::panic,
    reason = "integration tests fail by panicking"
)]

#[allow(
    dead_code,
    reason = "each test binary uses only part of the shared helpers"
)]
mod common;

use common::*;
use futures_util::{SinkExt, StreamExt};
use nf_remote_server::{pinned_client_config, RemoteServer};
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;
use tokio::io::AsyncReadExt;
use tokio::net::TcpStream;
use tokio_tungstenite::tungstenite::Message as WsMessage;

/// Longer than the setup timeout of `impatient_server`, with room for a busy
/// machine.
const PAST_DEADLINE: Duration = Duration::from_secs(5);

/// A server whose setup timeout is 500 ms instead of 10 s.
async fn impatient_server(label: &str) -> (Arc<RemoteServer>, PathBuf) {
    start_with(label, TestBackend::new(), |config| {
        config.setup_timeout = Duration::from_millis(500);
    })
    .await
}

async fn tls_only(server: &RemoteServer) -> tokio_rustls::client::TlsStream<TcpStream> {
    let tcp = TcpStream::connect(server.local_addr()).await.unwrap();
    let config = pinned_client_config(&server.pin()).unwrap();
    let name = rustls::pki_types::ServerName::try_from("127.0.0.1").unwrap();
    tokio_rustls::TlsConnector::from(Arc::new(config))
        .connect(name, tcp)
        .await
        .unwrap()
}

#[tokio::test]
async fn a_client_that_never_sends_the_websocket_request_is_dropped() {
    let (server, dir) = impatient_server("hostile-upgrade").await;
    let mut tls = tls_only(&server).await;
    let read = tokio::time::timeout(PAST_DEADLINE, tls.read(&mut [0_u8; 16])).await;
    assert!(read.is_ok(), "the server still holds the stalled handshake");
    server.shutdown();
    let _ = std::fs::remove_dir_all(dir);
}

#[tokio::test]
async fn a_client_that_never_signs_in_is_dropped() {
    let (server, dir) = impatient_server("hostile-auth").await;
    let mut socket = connect(&server, &server.pin()).await.unwrap();
    // Pings keep the idle timeout away, so only a sign-in deadline can end it.
    let closed = tokio::time::timeout(PAST_DEADLINE, async {
        loop {
            if socket
                .send(WsMessage::Ping(Vec::new().into()))
                .await
                .is_err()
            {
                return;
            }
            match tokio::time::timeout(Duration::from_millis(100), socket.next()).await {
                Ok(None | Some(Err(_)) | Some(Ok(WsMessage::Close(_)))) => return,
                _ => tokio::time::sleep(Duration::from_millis(100)).await,
            }
        }
    })
    .await;
    assert!(closed.is_ok(), "an unpaired client stays connected");
    server.shutdown();
    let _ = std::fs::remove_dir_all(dir);
}

#[tokio::test]
async fn one_address_cannot_take_every_connection() {
    let (server, _backend, dir) = start_server("hostile-many").await;
    let mut open = Vec::new();
    for _ in 0..40 {
        if let Ok(socket) = connect(&server, &server.pin()).await {
            open.push(socket);
        }
    }
    assert!(open.len() >= 8, "a phone that reconnects still fits");
    assert!(
        open.len() <= 16,
        "{} connections from one address",
        open.len()
    );

    // Closing them makes room again.
    drop(open);
    for _ in 0..100 {
        if connect(&server, &server.pin()).await.is_ok() {
            server.shutdown();
            let _ = std::fs::remove_dir_all(dir);
            return;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    panic!("a closed connection still counts");
}
