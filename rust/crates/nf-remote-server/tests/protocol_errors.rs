//! Inbound protocol errors: malformed frames, wrong state, limits and rate limits.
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
use nf_remote_proto::{Auth, AuthMethod, ErrorCode, ErrorPayload, Message, MessageBody};
use tokio_tungstenite::tungstenite::Message as WsMessage;

fn expect_error(message: Message) -> ErrorPayload {
    match message.body {
        MessageBody::Error(error) => error,
        other => panic!("expected error, got {other:?}"),
    }
}

fn is_reset(error: &tokio_tungstenite::tungstenite::Error) -> bool {
    matches!(
        error,
        tokio_tungstenite::tungstenite::Error::Io(io)
            if matches!(
                io.kind(),
                std::io::ErrorKind::ConnectionAborted | std::io::ErrorKind::ConnectionReset
            )
    )
}

async fn send_raw(socket: &mut Socket, text: &str) {
    socket.send(WsMessage::Text(text.into())).await.unwrap();
}

async fn connect_and_hello(server: &nf_remote_server::RemoteServer) -> Socket {
    let mut socket = connect(server, &server.pin())
        .await
        .expect("pinned connect");
    send(&mut socket, "h-1", MessageBody::Hello(test_hello())).await;
    assert!(matches!(
        receive(&mut socket).await.body,
        MessageBody::HelloAck(_)
    ));
    socket
}

fn auth_with_code(code: &str) -> MessageBody {
    MessageBody::Auth(Auth {
        method: AuthMethod::PairingCode,
        token: None,
        code: Some(code.to_string()),
        device_name: None,
    })
}

#[tokio::test]
async fn unparseable_text_gets_invalid_argument_without_reply_id() {
    let (server, _backend, _dir) = start_server("garbage").await;
    let mut socket = connect(&server, &server.pin()).await.unwrap();
    send_raw(&mut socket, "not json at all").await;
    let error = expect_error(receive(&mut socket).await);
    assert_eq!(error.code, ErrorCode::InvalidArgument);
    assert!(error.message.starts_with("Malformed NFRP message"));
    assert_eq!(error.reply_to, None);
}

#[tokio::test]
async fn malformed_payload_of_a_known_type_names_the_type() {
    let cases = [
        (
            r#"{"id":"m-1","type":"set_volume","version":1}"#,
            "set_volume",
        ),
        (
            r#"{"id":"m-2","type":"hello","version":1,"clientName":5}"#,
            "hello",
        ),
    ];
    let (server, _backend, _dir) = start_server("malformed-payload").await;
    for (raw, want_type) in cases {
        let mut socket = connect(&server, &server.pin()).await.unwrap();
        send_raw(&mut socket, raw).await;
        let error = expect_error(receive(&mut socket).await);
        assert_eq!(error.code, ErrorCode::InvalidArgument, "{raw}");
        assert_eq!(error.message, format!("Malformed {want_type} payload."));
        assert!(error.reply_to.is_some(), "a valid id is echoed back");
    }
}

#[tokio::test]
async fn unknown_message_type_gets_unknown_message_with_the_request_id() {
    let (server, _backend, _dir) = start_server("unknown-type").await;
    let mut socket = connect(&server, &server.pin()).await.unwrap();
    send_raw(&mut socket, r#"{"id":"u-1","type":"teleport","version":1}"#).await;
    let error = expect_error(receive(&mut socket).await);
    assert_eq!(error.code, ErrorCode::UnknownMessage);
    assert_eq!(error.reply_to.as_deref(), Some("u-1"));
}

#[tokio::test]
async fn invalid_message_id_is_not_echoed_back() {
    let (server, _backend, _dir) = start_server("bad-id").await;
    let mut socket = connect(&server, &server.pin()).await.unwrap();
    send_raw(
        &mut socket,
        r#"{"id":"has space","type":"teleport","version":1}"#,
    )
    .await;
    let error = expect_error(receive(&mut socket).await);
    assert_eq!(error.code, ErrorCode::UnknownMessage);
    assert_eq!(error.reply_to, None);
}

#[tokio::test]
async fn unsupported_protocol_version_is_reported_then_the_socket_closes() {
    let (server, _backend, _dir) = start_server("version").await;
    let mut socket = connect(&server, &server.pin()).await.unwrap();
    send_raw(&mut socket, r#"{"id":"v-1","type":"hello","version":2}"#).await;
    let error = expect_error(receive(&mut socket).await);
    assert_eq!(error.code, ErrorCode::UnsupportedVersion);
    assert!(!error.retryable);
    match socket.next().await {
        Some(Ok(WsMessage::Close(Some(frame)))) => {
            assert_eq!(u16::from(frame.code), 1002);
        }
        other => panic!("expected close 1002, got {other:?}"),
    }
}

#[tokio::test]
async fn desktop_only_message_types_are_refused_from_the_phone() {
    let (server, _backend, _dir) = start_server("desktop-only").await;
    let mut socket = connect(&server, &server.pin()).await.unwrap();
    send(
        &mut socket,
        "d-1",
        MessageBody::Ack(nf_remote_proto::Ack {
            reply_to: "x".to_string(),
            request_type: "set_volume".to_string(),
            ok: true,
        }),
    )
    .await;
    let error = expect_error(receive(&mut socket).await);
    assert_eq!(error.code, ErrorCode::InvalidArgument);
    assert!(error.message.contains("sent by the desktop"));
    assert_eq!(error.reply_to.as_deref(), Some("d-1"));
}

#[tokio::test]
async fn commands_before_hello_need_pairing_first() {
    let (server, _backend, _dir) = start_server("before-hello").await;
    let mut socket = connect(&server, &server.pin()).await.unwrap();
    send(
        &mut socket,
        "c-1",
        MessageBody::SetMute(nf_remote_proto::SetMute { mute: true }),
    )
    .await;
    let error = expect_error(receive(&mut socket).await);
    assert_eq!(error.code, ErrorCode::NotAuthenticated);
    assert_eq!(error.reply_to.as_deref(), Some("c-1"));
}

#[tokio::test]
async fn auth_before_hello_and_a_second_hello_are_refused() {
    let (server, _backend, _dir) = start_server("hello-order").await;
    let mut socket = connect(&server, &server.pin()).await.unwrap();
    send(&mut socket, "a-1", auth_with_code("000000")).await;
    let error = expect_error(receive(&mut socket).await);
    assert_eq!(error.code, ErrorCode::NotAuthenticated);
    assert_eq!(error.message, "Send hello before auth.");

    send(&mut socket, "h-1", MessageBody::Hello(test_hello())).await;
    assert!(matches!(
        receive(&mut socket).await.body,
        MessageBody::HelloAck(_)
    ));
    send(&mut socket, "h-2", MessageBody::Hello(test_hello())).await;
    let error = expect_error(receive(&mut socket).await);
    assert_eq!(error.code, ErrorCode::InvalidArgument);
    assert_eq!(error.message, "hello is only valid once, before auth.");
}

#[tokio::test]
async fn fourth_hello_from_one_address_is_rate_limited() {
    let (server, _backend, _dir) = start_server("hello-rate").await;
    for index in 0..3 {
        let mut socket = connect(&server, &server.pin()).await.unwrap();
        send(
            &mut socket,
            &format!("h-{index}"),
            MessageBody::Hello(test_hello()),
        )
        .await;
        assert!(matches!(
            receive(&mut socket).await.body,
            MessageBody::HelloAck(_)
        ));
    }
    let mut socket = connect(&server, &server.pin()).await.unwrap();
    send(&mut socket, "h-9", MessageBody::Hello(test_hello())).await;
    let error = expect_error(receive(&mut socket).await);
    assert_eq!(error.code, ErrorCode::RateLimited);
    assert!(error.retryable);
    let retry = error
        .details
        .as_ref()
        .and_then(|details| details["retryAfterMs"].as_u64())
        .expect("retryAfterMs detail");
    assert!((1..=60_000).contains(&retry), "retry {retry}");
}

#[tokio::test]
async fn wrong_pairing_codes_then_rate_limit_on_the_sixth_auth() {
    let (server, _backend, _dir) = start_server("auth-rate").await;
    let _ticket = server.start_pairing().expect("armed");
    let mut socket = connect_and_hello(&server).await;
    for index in 0..5 {
        send(&mut socket, &format!("a-{index}"), auth_with_code("999999")).await;
        let error = expect_error(receive(&mut socket).await);
        assert_eq!(error.code, ErrorCode::PairingInvalid, "attempt {index}");
    }
    send(&mut socket, "a-5", auth_with_code("999999")).await;
    let error = expect_error(receive(&mut socket).await);
    assert_eq!(error.code, ErrorCode::RateLimited);
}

#[tokio::test]
async fn auth_without_an_armed_pairing_reports_pairing_expired() {
    let (server, _backend, _dir) = start_server("no-pairing").await;
    let mut socket = connect_and_hello(&server).await;
    send(&mut socket, "a-1", auth_with_code("123456")).await;
    let error = expect_error(receive(&mut socket).await);
    assert_eq!(error.code, ErrorCode::PairingExpired);
}

#[tokio::test]
async fn auth_with_an_unknown_token_is_refused_without_a_device() {
    let (server, _backend, _dir) = start_server("bad-token").await;
    let _ticket = server.start_pairing().expect("armed");
    let mut socket = connect_and_hello(&server).await;
    send(
        &mut socket,
        "a-1",
        MessageBody::Auth(Auth {
            method: AuthMethod::PairingToken,
            token: Some("not-a-real-token".to_string()),
            code: None,
            device_name: None,
        }),
    )
    .await;
    let error = expect_error(receive(&mut socket).await);
    assert_eq!(error.code, ErrorCode::PairingInvalid);
    assert!(server.devices().unwrap().is_empty());
}

#[tokio::test]
async fn binary_frame_without_an_open_mic_stream_is_refused() {
    let (server, _backend, _dir) = start_server("stray-binary").await;
    let mut socket = connect(&server, &server.pin()).await.unwrap();
    socket
        .send(WsMessage::Binary(vec![0_u8; 16].into()))
        .await
        .unwrap();
    let error = expect_error(receive(&mut socket).await);
    assert_eq!(error.code, ErrorCode::InvalidArgument);
    assert_eq!(error.message, "Binary frames need an open mic stream.");
}

#[tokio::test]
async fn oversized_text_frame_is_refused_and_the_socket_ends() {
    let (server, _backend, _dir) = start_server("too-large").await;
    let mut socket = connect(&server, &server.pin()).await.unwrap();
    let padding = "x".repeat(300 * 1024);
    let frame = format!(r#"{{"id":"big-1","type":"hello","version":1,"pad":"{padding}"}}"#);
    // The server may drop the connection before the client has written the
    // whole frame (Windows reports ConnectionAborted): the reset is the refusal.
    if let Err(error) = socket.send(WsMessage::Text(frame.into())).await {
        assert!(is_reset(&error), "unexpected send error: {error:?}");
        return;
    }
    loop {
        let next = tokio::time::timeout(std::time::Duration::from_secs(5), socket.next())
            .await
            .expect("receive timeout");
        match next {
            Some(Ok(WsMessage::Text(text))) => {
                let error = expect_error(Message::parse_json(text.as_str()).unwrap());
                assert_eq!(error.code, ErrorCode::MessageTooLarge);
                assert!(!error.retryable);
                break;
            }
            Some(Ok(WsMessage::Ping(_) | WsMessage::Pong(_))) => {}
            // The reset can also beat the reply to the client.
            Some(Err(error)) if is_reset(&error) => return,
            other => panic!("expected message_too_large, got {other:?}"),
        }
    }
    // The close frame may race with the peer reset, so only the end is fixed.
    match socket.next().await {
        None | Some(Err(_)) | Some(Ok(WsMessage::Close(_))) => {}
        other => panic!("socket should end after an oversized frame, got {other:?}"),
    }
}
