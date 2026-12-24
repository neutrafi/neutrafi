//! Pairing with the typed code: the check number, the two answers, and what
//! happens to a phone nobody has allowed yet (protocol §6.1).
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
use nf_remote_proto::{Auth, AuthMethod, ErrorCode, MessageBody, SetMute, SurveyJoin, SurveyRole};
use nf_remote_server::{
    check_number, pairing_commitment, parse_pin, RemoteServer, RemoteServerConfig, TlsIdentity,
};
use std::net::SocketAddr;
use std::sync::Arc;
use std::time::Duration;
use tokio::net::TcpListener;
use tokio_tungstenite::tungstenite::Message as WsMessage;

/// Long enough for a connection to look at the answers a few times.
const A_WHILE: Duration = Duration::from_millis(700);

async fn server_with(
    label: &str,
    change: impl FnOnce(&mut RemoteServerConfig),
) -> (Arc<RemoteServer>, Arc<TestBackend>) {
    let backend = TestBackend::new();
    let (server, _dir) = start_with(label, backend.clone(), change).await;
    (server, backend)
}

/// A phone that shows its number and waits, with that number.
async fn waiting_phone(server: &RemoteServer) -> (Socket, String) {
    let ticket = server.start_pairing().expect("pairing armed");
    let mut socket = connect(server, &server.pin()).await.unwrap();
    let number = number_on_phone(&mut socket, &server.pin(), &ticket.code).await;
    (socket, number)
}

fn devices(server: &RemoteServer) -> usize {
    server.devices().unwrap().len()
}

#[test]
fn commitment_and_number_match_the_examples_shared_with_the_phone() {
    let path = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../../docs/protocol/examples/pairing_number.jsonl"
    );
    let examples = std::fs::read_to_string(path).unwrap();
    assert!(examples.lines().count() >= 5);
    for line in examples.lines() {
        let example: serde_json::Value = serde_json::from_str(line).unwrap();
        let text = |key: &str| example[key].as_str().unwrap().to_string();
        let nonce = |key: &str| parse_pin(&format!("sha256:{}", text(key))).unwrap();
        let desktop = nonce("desktopNonce");
        assert_eq!(pairing_commitment(&desktop), text("commitment"), "{line}");
        let pin = parse_pin(&text("pin")).unwrap();
        let number = check_number(&pin, &nonce("phoneNonce"), &desktop);
        assert_eq!(number, text("number"), "{line}");
    }
}

#[tokio::test]
async fn both_screens_show_the_same_number_and_the_phones_name() {
    let (server, backend) = server_with("code-number", |_| {}).await;
    let ticket = server.start_pairing().expect("pairing armed");
    let mut socket = connect(&server, &server.pin()).await.unwrap();
    send_code(&mut socket, &ticket.code).await;
    assert!(!server.pairing_armed(), "a right code closes the window");
    assert_eq!(server.pairing_question(), None, "no number yet");
    drop(socket);

    let before = backend.status_changes();
    let (_socket, number) = waiting_phone(&server).await;
    let question = server.pairing_question().expect("a question is open");
    assert_eq!(question.number, number);
    assert_eq!(question.phone_name, "Code Phone");
    wait_until("the desktop hears of the question", || {
        backend.status_changes() > before + 1
    })
    .await;
    server.shutdown();
}

#[tokio::test]
async fn a_right_code_gives_no_token_until_both_people_agreed() {
    let (server, _backend) = server_with("code-both", |_| {}).await;
    // The phone says yes first.
    let (mut socket, _) = waiting_phone(&server).await;
    confirm_number(&mut socket).await;
    assert_no_type(&mut socket, "auth_ok", A_WHILE).await;
    assert_eq!(devices(&server), 0);
    allow_phone(&server);
    let MessageBody::AuthOk(ok) = receive(&mut socket).await.body else {
        panic!("expected auth_ok");
    };
    let token = ok.pairing_token.expect("a first pairing returns a token");
    assert_eq!(server.devices().unwrap()[0].label, "Code Phone");
    receive_type(&mut socket, "state").await;
    drop(socket);
    let mut again = connect(&server, &server.pin()).await.unwrap();
    assert_eq!(authenticate(&mut again, &token).await, None);

    // The computer allows first.
    let (mut socket, _) = waiting_phone(&server).await;
    allow_phone(&server);
    assert_eq!(server.pairing_question(), None, "it is answered");
    assert_no_type(&mut socket, "auth_ok", A_WHILE).await;
    assert_eq!(devices(&server), 1);
    confirm_number(&mut socket).await;
    receive_type(&mut socket, "auth_ok").await;
    assert_eq!(devices(&server), 2);
    server.shutdown();
}

#[tokio::test]
async fn dont_allow_ends_the_pairing_and_stores_nothing() {
    let (server, _backend) = server_with("code-refused", |_| {}).await;
    let (mut socket, _) = waiting_phone(&server).await;
    confirm_number(&mut socket).await;
    let question = server.pairing_question().expect("a question is open");
    assert!(server.answer_pairing(question.id, false));
    assert!(
        !server.answer_pairing(question.id, true),
        "the first answer counts"
    );
    assert_eq!(server.pairing_question(), None);
    let error = next_error(&mut socket).await;
    assert_eq!(error.code, ErrorCode::PermissionDenied);
    assert_eq!(error.reply_to.as_deref(), Some("a-1"));
    assert!(!error.retryable);
    wait_for_close(&mut socket, Duration::from_secs(2)).await;
    assert_eq!(devices(&server), 0);
    server.shutdown();
}

#[tokio::test]
async fn a_question_nobody_answers_ends_by_itself() {
    for (confirm, allow) in [(false, false), (true, false), (false, true)] {
        let (server, backend) = server_with("code-timeout", |config| {
            config.question_timeout = Duration::from_secs(1);
        })
        .await;
        let (mut socket, _) = waiting_phone(&server).await;
        let id = server.pairing_question().expect("a question is open").id;
        if confirm {
            confirm_number(&mut socket).await;
        }
        if allow {
            allow_phone(&server);
        }
        let before = backend.status_changes();
        let error = next_error(&mut socket).await;
        assert_eq!(error.code, ErrorCode::PairingExpired);
        assert_eq!(error.reply_to.as_deref(), Some("a-1"));
        wait_for_close(&mut socket, Duration::from_secs(2)).await;
        assert_eq!(server.pairing_question(), None);
        assert!(backend.status_changes() > before, "the desktop hears of it");
        assert!(!server.answer_pairing(id, true), "too late");
        assert_eq!(devices(&server), 0);
        server.shutdown();
    }
}

#[tokio::test]
async fn a_phone_that_goes_away_takes_its_question_with_it() {
    let (server, backend) = server_with("code-gone", |_| {}).await;
    let (socket, _) = waiting_phone(&server).await;
    let id = server.pairing_question().expect("a question is open").id;
    let before = backend.status_changes();
    drop(socket);
    wait_until("the question goes away", || {
        server.pairing_question().is_none()
    })
    .await;
    wait_until("the desktop hears of it", || {
        backend.status_changes() > before
    })
    .await;
    assert!(!server.answer_pairing(id, true));

    // "No" on the phone after "Allow" on the computer.
    let (mut socket, _) = waiting_phone(&server).await;
    allow_phone(&server);
    socket.close(None).await.unwrap();
    drop(socket);
    // The next phone can ask, so the first pairing is over.
    tokio::time::sleep(A_WHILE).await;
    let (_socket, _) = waiting_phone(&server).await;
    assert_eq!(devices(&server), 0);
    server.shutdown();
}

#[tokio::test]
async fn an_answer_for_an_earlier_phone_does_not_let_in_the_next_one() {
    let (server, _backend) = server_with("code-stale-answer", |_| {}).await;
    let (socket, _) = waiting_phone(&server).await;
    let old = server.pairing_question().expect("a question is open").id;
    drop(socket);
    wait_until("the question goes away", || {
        server.pairing_question().is_none()
    })
    .await;
    let (_socket, _) = waiting_phone(&server).await;
    assert!(!server.answer_pairing(old, true));
    assert!(server.pairing_question().is_some(), "still unanswered");
    server.shutdown();
}

#[tokio::test]
async fn a_waiting_phone_is_not_signed_in() {
    let (server, backend) = server_with("code-waiting", |_| {}).await;
    let (mut socket, number) = waiting_phone(&server).await;
    let join = SurveyJoin {
        survey_id: None,
        role: SurveyRole::PhoneMic,
    };
    for body in [
        MessageBody::SetMute(SetMute { mute: true }),
        MessageBody::SurveyJoin(join),
    ] {
        send(&mut socket, "c-1", body).await;
        let error = next_error(&mut socket).await;
        assert_eq!(error.code, ErrorCode::NotAuthenticated);
    }
    assert!(backend.calls().is_empty());

    let ticket = server.start_pairing().expect("pairing armed");
    let with_token = MessageBody::Auth(Auth {
        method: AuthMethod::PairingToken,
        token: Some(ticket.token),
        code: None,
        device_name: None,
    });
    // A second nonce would let the phone pick the number.
    for body in [with_token, auth_with_code(&ticket.code), pairing_nonce(8)] {
        send(&mut socket, "c-2", body).await;
        let error = next_error(&mut socket).await;
        assert_eq!(error.code, ErrorCode::InvalidArgument);
    }
    assert_eq!(server.pairing_question().unwrap().number, number);

    server.publish_state();
    assert_no_type(&mut socket, "state", A_WHILE).await;
    assert_eq!(server.live_connections().connections, 0);
    assert_eq!(devices(&server), 0);
    server.shutdown();
}

#[tokio::test]
async fn pairing_steps_out_of_order_are_refused() {
    let (server, _backend) = server_with("code-order", |_| {}).await;
    let ticket = server.start_pairing().expect("pairing armed");
    let mut socket = connect(&server, &server.pin()).await.unwrap();
    send(&mut socket, "n-0", pairing_nonce(7)).await;
    let error = next_error(&mut socket).await;
    assert_eq!(error.code, ErrorCode::InvalidArgument, "before a code");

    send_code(&mut socket, &ticket.code).await;
    confirm_number(&mut socket).await;
    let error = next_error(&mut socket).await;
    assert_eq!(error.code, ErrorCode::InvalidArgument, "before a number");
    assert_eq!(server.pairing_question(), None);
    server.shutdown();
}

#[tokio::test]
async fn a_second_phone_neither_replaces_the_question_nor_loses_its_code() {
    let (server, _backend) = server_with("code-second", |_| {}).await;
    let (first, _) = waiting_phone(&server).await;
    let question = server.pairing_question();
    let ticket = server.start_pairing().expect("a new code");

    let mut second = connect(&server, &server.pin()).await.unwrap();
    send(&mut second, "h-1", MessageBody::Hello(test_hello())).await;
    receive_type(&mut second, "hello_ack").await;
    send(&mut second, "a-1", auth_with_code(&ticket.code)).await;
    let error = next_error(&mut second).await;
    assert_eq!(error.code, ErrorCode::NotAvailable);
    assert!(error.retryable);
    assert_eq!(server.pairing_question(), question);
    assert!(server.pairing_armed(), "the code still works");

    drop(first);
    wait_until("the question goes away", || {
        server.pairing_question().is_none()
    })
    .await;
    send(&mut second, "a-2", auth_with_code(&ticket.code)).await;
    receive_type(&mut second, "pairing_commitment").await;
    server.shutdown();
}

#[tokio::test]
async fn the_sign_in_limit_ends_a_phone_without_a_question_only() {
    let (server, _backend) = server_with("code-sign-in-limit", |config| {
        config.setup_timeout = Duration::from_millis(500);
    })
    .await;
    let ticket = server.start_pairing().expect("pairing armed");
    let mut silent = connect(&server, &server.pin()).await.unwrap();
    send_code(&mut silent, &ticket.code).await;
    wait_for_close(&mut silent, Duration::from_secs(2)).await;

    let (mut socket, _) = waiting_phone(&server).await;
    tokio::time::sleep(Duration::from_millis(1_200)).await;
    allow_phone(&server);
    confirm_number(&mut socket).await;
    receive_type(&mut socket, "auth_ok").await;
    server.shutdown();
}

/// A device in the middle with a certificate of its own. It passes every message
/// on unchanged in both directions, so only the certificates differ.
async fn machine_in_the_middle(desktop: SocketAddr, desktop_pin: String) -> (SocketAddr, String) {
    let identity = TlsIdentity::load_or_generate(temp_dir("middle"), &[]).unwrap();
    let pin = identity.pin();
    let acceptor = tokio_rustls::TlsAcceptor::from(identity.server_config().unwrap());
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move {
        let (stream, _) = listener.accept().await.unwrap();
        let tls = acceptor.accept(stream).await.unwrap();
        let mut phone = tokio_tungstenite::accept_async(tls).await.unwrap();
        let mut desktop = connect_to(desktop, &desktop_pin).await.unwrap();
        loop {
            let sent = tokio::select! {
                Some(Ok(frame @ WsMessage::Text(_))) = phone.next() => desktop.send(frame).await,
                Some(Ok(frame @ WsMessage::Text(_))) = desktop.next() => phone.send(frame).await,
                else => return,
            };
            if sent.is_err() {
                return;
            }
        }
    });
    (addr, pin)
}

#[tokio::test]
async fn a_machine_in_the_middle_makes_the_two_numbers_differ() {
    let (server, _backend) = server_with("code-middle", |_| {}).await;
    let ticket = server.start_pairing().expect("pairing armed");
    let (addr, pin) = machine_in_the_middle(server.local_addr(), server.pin()).await;
    assert_ne!(pin, server.pin());

    // The phone took this pin from mDNS, so its TLS connection is fine.
    let mut socket = connect_to(addr, &pin).await.unwrap();
    let on_phone = number_on_phone(&mut socket, &pin, &ticket.code).await;
    let on_computer = server.pairing_question().expect("a question is open");
    assert_ne!(on_phone, on_computer.number);
    assert_eq!(devices(&server), 0);
    server.shutdown();
}
