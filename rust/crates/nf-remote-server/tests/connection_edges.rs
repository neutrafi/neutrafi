//! Connection-level edges: handshake refusals (origin, path, plain bytes) and
//! control frames from the phone.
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
use nf_remote_proto::MessageBody;
use nf_remote_server::{pinned_client_config, RemoteServer};
use rustls::pki_types::ServerName;
use std::net::SocketAddr;
use std::sync::Arc;
use std::time::Duration;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;
use tokio_rustls::TlsConnector;
use tokio_tungstenite::client_async;
use tokio_tungstenite::tungstenite::client::IntoClientRequest;
use tokio_tungstenite::tungstenite::{Error as WsError, Message as WsMessage};

/// A pinned TLS connection and WebSocket handshake with a chosen path and
/// optional `Origin` header.
async fn handshake(
    server: &RemoteServer,
    path: &str,
    origin: Option<&str>,
) -> Result<Socket, WsError> {
    let addr: SocketAddr = server.local_addr();
    let tcp = TcpStream::connect(addr).await.unwrap();
    let connector = TlsConnector::from(Arc::new(pinned_client_config(&server.pin()).unwrap()));
    let name = ServerName::try_from("127.0.0.1").unwrap();
    let tls = connector.connect(name, tcp).await.unwrap();
    let mut request = format!("wss://127.0.0.1:{}{path}", addr.port())
        .into_client_request()
        .unwrap();
    if let Some(origin) = origin {
        request
            .headers_mut()
            .insert("origin", origin.parse().unwrap());
    }
    client_async(request, tls).await.map(|(socket, _)| socket)
}

#[tokio::test]
async fn a_browser_origin_is_refused_at_the_handshake() {
    let (server, _backend, dir) = start_server("conn-origin").await;
    match handshake(&server, "/v1", Some("https://example.test")).await {
        Err(WsError::Http(response)) => assert_eq!(response.status().as_u16(), 403),
        Err(other) => panic!("expected an HTTP refusal, got {other:?}"),
        Ok(_) => panic!("an Origin header must not be accepted"),
    }
    // Without the header the same server accepts the handshake.
    assert!(handshake(&server, "/v1", None).await.is_ok());
    server.shutdown();
    let _ = std::fs::remove_dir_all(dir);
}

#[tokio::test]
async fn an_unknown_path_is_refused_with_not_found() {
    let (server, _backend, dir) = start_server("conn-path").await;
    match handshake(&server, "/v2", None).await {
        Err(WsError::Http(response)) => assert_eq!(response.status().as_u16(), 404),
        Err(other) => panic!("expected an HTTP refusal, got {other:?}"),
        Ok(_) => panic!("an unknown path must not upgrade"),
    }
    server.shutdown();
    let _ = std::fs::remove_dir_all(dir);
}

#[tokio::test]
async fn plain_bytes_on_the_port_get_only_a_tls_alert_and_the_socket_closes() {
    let (server, _backend, dir) = start_server("conn-plain").await;
    let mut raw = TcpStream::connect(server.local_addr()).await.unwrap();
    raw.write_all(b"GET /v1 HTTP/1.1\r\nHost: 127.0.0.1\r\n\r\n")
        .await
        .unwrap();
    let mut reply = Vec::new();
    tokio::time::timeout(Duration::from_secs(5), raw.read_to_end(&mut reply))
        .await
        .expect("server closes the socket")
        .ok();
    // 0x15 is a TLS alert record: no HTTP response and no WebSocket frames.
    assert!(
        reply.first().is_none_or(|byte| *byte == 0x15),
        "unexpected reply: {reply:?}"
    );
    assert!(!reply.starts_with(b"HTTP/"));
    server.shutdown();
    let _ = std::fs::remove_dir_all(dir);
}

#[tokio::test]
async fn ping_is_answered_with_the_same_payload_and_pong_is_ignored() {
    let (server, _backend, dir) = start_server("conn-ping").await;
    let mut socket = connect(&server, &server.pin()).await.unwrap();

    socket
        .send(WsMessage::Ping(vec![1, 2, 3].into()))
        .await
        .unwrap();
    let pong = tokio::time::timeout(Duration::from_secs(5), async {
        loop {
            match socket.next().await {
                Some(Ok(WsMessage::Pong(payload))) => return payload,
                Some(Ok(_)) => {}
                other => panic!("connection ended before pong: {other:?}"),
            }
        }
    })
    .await
    .expect("pong arrives");
    assert_eq!(pong.as_ref(), &[1, 2, 3]);

    // An unsolicited pong from the phone does not disturb the connection.
    socket.send(WsMessage::Pong(vec![9].into())).await.unwrap();
    send(&mut socket, "h-1", MessageBody::Hello(test_hello())).await;
    assert!(matches!(
        receive(&mut socket).await.body,
        MessageBody::HelloAck(_)
    ));
    server.shutdown();
    let _ = std::fs::remove_dir_all(dir);
}
