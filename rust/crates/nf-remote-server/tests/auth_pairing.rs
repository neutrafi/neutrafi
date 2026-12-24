//! Authentication edges: pairing by code, expired QR tokens, session tokens,
//! a store that cannot write, forgetting a phone, and server identity fields.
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
use nf_remote_proto::{Auth, AuthMethod, Capability, ErrorCode, ForgetDevice, MessageBody};
use nf_remote_server::BindMode;

fn auth(method: AuthMethod, token: Option<String>, code: Option<String>) -> MessageBody {
    MessageBody::Auth(Auth {
        method,
        token,
        code,
        device_name: Some("Auth Phone".to_string()),
    })
}

#[tokio::test]
async fn a_paired_phone_reconnects_as_often_as_its_network_drops() {
    let (server, _backend, _dir) = start_server("quick-reconnects").await;
    let ticket = server.start_pairing().expect("pairing armed");
    let (first, _device, _session, pairing) =
        pair_phone(&server, &ticket, "Roaming Phone", vec![Capability::Control]).await;
    drop(first);
    for _ in 0..6 {
        let mut socket = connect(&server, &server.pin()).await.unwrap();
        assert_eq!(authenticate(&mut socket, &pairing).await, None);
    }
    server.shutdown();
}

async fn hello_only(server: &nf_remote_server::RemoteServer) -> Socket {
    let mut socket = connect(server, &server.pin()).await.unwrap();
    send(&mut socket, "h-1", MessageBody::Hello(test_hello())).await;
    receive(&mut socket).await;
    socket
}

#[tokio::test]
async fn a_second_auth_on_an_authenticated_connection_is_refused() {
    let (server, _backend, dir) = start_server("auth-twice").await;
    let ticket = server.start_pairing().expect("pairing armed");
    let (mut socket, _, _, _) =
        pair_phone(&server, &ticket, "Once", vec![Capability::Control]).await;
    send(
        &mut socket,
        "a-2",
        auth(AuthMethod::PairingToken, Some(ticket.token.clone()), None),
    )
    .await;
    let error = next_error(&mut socket).await;
    assert_eq!(error.code, ErrorCode::InvalidArgument);
    assert_eq!(error.message, "This connection is already authenticated.");
    assert_eq!(error.reply_to.as_deref(), Some("a-2"));
    server.shutdown();
    let _ = std::fs::remove_dir_all(dir);
}

#[tokio::test]
async fn pairing_code_pairs_a_phone_and_the_code_works_once() {
    let (server, _backend, dir) = start_server("auth-code").await;
    let ticket = server.start_pairing().expect("pairing armed");
    let mut socket = connect(&server, &server.pin()).await.unwrap();
    number_on_phone(&mut socket, &server.pin(), &ticket.code).await;
    allow_phone(&server);
    confirm_number(&mut socket).await;
    match receive(&mut socket).await.body {
        MessageBody::AuthOk(ok) => {
            assert!(ok.pairing_token.is_some(), "code pairing returns a token");
            assert!(!ok.session_token.is_empty());
        }
        other => panic!("expected auth_ok, got {other:?}"),
    }
    assert_eq!(server.devices().unwrap().len(), 1);
    assert!(!server.pairing_armed(), "a used code closes the window");

    let mut second = hello_only(&server).await;
    send(
        &mut second,
        "a-2",
        auth(AuthMethod::PairingCode, None, Some(ticket.code.clone())),
    )
    .await;
    let error = next_error(&mut second).await;
    assert_eq!(error.code, ErrorCode::PairingExpired);
    assert_eq!(server.devices().unwrap().len(), 1);
    server.shutdown();
    let _ = std::fs::remove_dir_all(dir);
}

#[tokio::test]
async fn session_token_reauthenticates_once_and_is_then_spent() {
    let (server, _backend, dir) = start_server("auth-session").await;
    let ticket = server.start_pairing().expect("pairing armed");
    let (mut first, _, session, _) =
        pair_phone(&server, &ticket, "Returning", vec![Capability::Control]).await;
    let _ = first.close(None).await;

    let mut again = hello_only(&server).await;
    send(
        &mut again,
        "a-1",
        auth(AuthMethod::SessionToken, Some(session.clone()), None),
    )
    .await;
    match receive(&mut again).await.body {
        MessageBody::AuthOk(ok) => {
            assert!(ok.pairing_token.is_none(), "no new pairing token");
            assert_ne!(ok.session_token, session, "a fresh session token");
        }
        other => panic!("expected auth_ok, got {other:?}"),
    }

    let mut replay = hello_only(&server).await;
    send(
        &mut replay,
        "a-2",
        auth(AuthMethod::SessionToken, Some(session), None),
    )
    .await;
    let error = next_error(&mut replay).await;
    assert_eq!(error.code, ErrorCode::NotAuthenticated);
    assert!(error.message.starts_with("The session token expired"));
    server.shutdown();
    let _ = std::fs::remove_dir_all(dir);
}

#[tokio::test]
async fn a_store_that_cannot_write_fails_token_pairing_with_internal() {
    let (server, _backend, dir) = start_server("auth-store-gone").await;
    let ticket = server.start_pairing().expect("pairing armed");
    std::fs::remove_dir_all(&dir).unwrap();

    let mut socket = hello_only(&server).await;
    send(
        &mut socket,
        "a-1",
        auth(AuthMethod::PairingToken, Some(ticket.token.clone()), None),
    )
    .await;
    let error = next_error(&mut socket).await;
    assert_eq!(error.code, ErrorCode::Internal);
    assert!(error.retryable);
    assert_eq!(error.message, "The desktop could not complete pairing.");
    server.shutdown();
}

#[tokio::test]
async fn a_code_pairing_when_the_store_cannot_write_is_internal() {
    let (server, _backend, dir) = start_server("auth-code-store-gone").await;
    let ticket = server.start_pairing().expect("pairing armed");
    std::fs::remove_dir_all(&dir).unwrap();

    let mut socket = connect(&server, &server.pin()).await.unwrap();
    number_on_phone(&mut socket, &server.pin(), &ticket.code).await;
    allow_phone(&server);
    confirm_number(&mut socket).await;
    let error = next_error(&mut socket).await;
    assert_eq!(error.code, ErrorCode::Internal);
    assert_eq!(error.reply_to.as_deref(), Some("a-1"));
    assert!(error.retryable);
    server.shutdown();
}

#[tokio::test]
async fn forgetting_a_phone_when_the_store_cannot_write_is_internal() {
    let (server, _backend, dir) = start_server("forget-store-gone").await;
    let ticket = server.start_pairing().expect("pairing armed");
    let (mut socket, _, _, _) =
        pair_phone(&server, &ticket, "Forgotten", vec![Capability::Control]).await;
    std::fs::remove_dir_all(&dir).unwrap();

    send(
        &mut socket,
        "f-1",
        MessageBody::ForgetDevice(ForgetDevice {}),
    )
    .await;
    let error = next_error(&mut socket).await;
    assert_eq!(error.code, ErrorCode::Internal);
    assert_eq!(error.reply_to.as_deref(), Some("f-1"));
    assert_eq!(
        error.message,
        "The desktop could not complete that request."
    );
    assert!(error.retryable);
    server.shutdown();
}

#[tokio::test]
async fn loopback_bind_mode_listens_on_loopback_without_an_explicit_address() {
    let (server, dir) = start_with("bind-mode", TestBackend::new(), |config| {
        config.bind_addr = None;
        config.bind = BindMode::Loopback;
    })
    .await;
    assert!(server.local_addr().ip().is_loopback());
    assert_eq!(server.local_addr().ip().to_string(), "127.0.0.1");
    server.shutdown();
    let _ = std::fs::remove_dir_all(dir);
}

#[tokio::test]
async fn server_identity_fields_and_debug_are_consistent() {
    let (server, _backend, dir) = start_server("server-identity").await;
    assert!(server.pairing_status().is_none(), "nothing is armed yet");
    let info = server.info();
    assert_eq!(info.local_addr, server.local_addr());
    assert!(!info.advertised, "mDNS is off for tests");
    assert!(!server.advertised());
    assert!(server.advertisement_error().is_none());
    let debug = format!("{server:?}");
    assert!(debug.starts_with("RemoteServer"));
    assert!(debug.contains(&server.local_addr().port().to_string()));
    assert!(debug.contains(&server.pin()), "the pin is public");
    assert!(server.pin().starts_with("sha256:"));
    assert!(server
        .pairing_uri(&server.start_pairing().unwrap())
        .contains("&name=Studio%20Mac"));
    server.shutdown();
    let _ = std::fs::remove_dir_all(dir);
}
