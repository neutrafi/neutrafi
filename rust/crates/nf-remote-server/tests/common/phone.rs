use super::*;

use futures_util::StreamExt;
use nf_remote_proto::{Message, MessageBody};
use nf_remote_server::RemoteServer;
use std::time::Duration;
use tokio_tungstenite::tungstenite::Message as WsMessage;

pub fn test_hello() -> nf_remote_proto::Hello {
    nf_remote_proto::Hello {
        client_name: "Test Phone".to_string(),
        client_version: "1.0.0".to_string(),
        platform: nf_remote_proto::Platform::Other,
        capabilities: vec![
            nf_remote_proto::Capability::Control,
            nf_remote_proto::Capability::SurveyMic,
        ],
    }
}

/// Poll the live registry; the server updates it on its own task.
pub async fn wait_for_live(server: &RemoteServer, expected: usize) {
    for _ in 0..300 {
        if server.live_connections().connections == expected {
            return;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    panic!(
        "live connections never reached {expected}: {:?}",
        server.live_connections()
    );
}

/// Authenticate a socket with a pairing token and return the auth_ok token.
pub async fn authenticate(socket: &mut Socket, token: &str) -> Option<String> {
    send(socket, "h-1", MessageBody::Hello(test_hello())).await;
    receive(socket).await;
    send(
        socket,
        "a-1",
        MessageBody::Auth(nf_remote_proto::Auth {
            method: nf_remote_proto::AuthMethod::PairingToken,
            token: Some(token.to_string()),
            code: None,
            device_name: Some("Test Phone".to_string()),
        }),
    )
    .await;
    match receive(socket).await.body {
        MessageBody::AuthOk(ack) => ack.pairing_token,
        other => panic!("expected auth_ok, got {other:?}"),
    }
}

/// Pair a phone with `name`, consume `hello_ack`, `auth_ok` and the initial
/// `state`, and return the socket, device id and session token.
pub async fn pair_phone(
    server: &RemoteServer,
    ticket: &nf_remote_server::PairingTicket,
    name: &str,
    capabilities: Vec<nf_remote_proto::Capability>,
) -> (Socket, String, String, String) {
    let mut socket = connect(server, &server.pin()).await.expect("connect");
    let mut hello = test_hello();
    hello.capabilities = capabilities;
    send(&mut socket, "h-1", MessageBody::Hello(hello)).await;
    assert!(matches!(
        receive(&mut socket).await.body,
        MessageBody::HelloAck(_)
    ));
    send(
        &mut socket,
        "a-1",
        MessageBody::Auth(nf_remote_proto::Auth {
            method: nf_remote_proto::AuthMethod::PairingToken,
            token: Some(ticket.token.clone()),
            code: None,
            device_name: Some(name.to_string()),
        }),
    )
    .await;
    let (session_token, pairing_token) = match receive(&mut socket).await.body {
        MessageBody::AuthOk(ack) => (
            ack.session_token,
            ack.pairing_token.expect("first pairing returns a token"),
        ),
        other => panic!("expected auth_ok, got {other:?}"),
    };
    assert!(matches!(
        receive(&mut socket).await.body,
        MessageBody::State(_)
    ));
    let device_id = server
        .devices()
        .unwrap()
        .into_iter()
        .find(|device| device.label == name)
        .expect("paired device row")
        .id;
    (socket, device_id, session_token, pairing_token)
}

pub fn auth_with_code(code: &str) -> MessageBody {
    MessageBody::Auth(nf_remote_proto::Auth {
        method: nf_remote_proto::AuthMethod::PairingCode,
        token: None,
        code: Some(code.to_string()),
        device_name: Some("Code Phone".to_string()),
    })
}

pub fn pairing_nonce(byte: u8) -> MessageBody {
    MessageBody::PairingNonce(nf_remote_proto::PairingNonce {
        nonce: format!("{byte:02x}").repeat(32),
    })
}

/// Send a right code as `a-1` and return the commitment.
pub async fn send_code(socket: &mut Socket, code: &str) -> String {
    send(socket, "h-1", MessageBody::Hello(test_hello())).await;
    receive_type(socket, "hello_ack").await;
    send(socket, "a-1", auth_with_code(code)).await;
    match receive(socket).await.body {
        MessageBody::PairingCommitment(answer) => answer.commitment,
        other => panic!("expected pairing_commitment, got {other:?}"),
    }
}

/// Type `code` on a phone that is connected with `pin`, and return the number
/// it shows.
pub async fn number_on_phone(socket: &mut Socket, pin: &str, code: &str) -> String {
    let commitment = send_code(socket, code).await;
    send(socket, "n-1", pairing_nonce(7)).await;
    let nonce = match receive(socket).await.body {
        MessageBody::PairingReveal(reveal) => reveal.nonce,
        other => panic!("expected pairing_reveal, got {other:?}"),
    };
    // A pin has the same digits as a nonce.
    let desktop_nonce = nf_remote_server::parse_pin(&format!("sha256:{nonce}")).unwrap();
    assert_eq!(
        nf_remote_server::pairing_commitment(&desktop_nonce),
        commitment
    );
    let pin = nf_remote_server::parse_pin(pin).unwrap();
    nf_remote_server::check_number(&pin, &[7; 32], &desktop_nonce)
}

/// Say "Yes" on the phone.
pub async fn confirm_number(socket: &mut Socket) {
    let yes = MessageBody::PairingConfirm(nf_remote_proto::PairingConfirm {});
    send(socket, "y-1", yes).await;
}

/// Allow the phone that asks, and check that somebody asked.
pub fn allow_phone(server: &RemoteServer) {
    let question = server.pairing_question().expect("a question is open");
    assert!(server.answer_pairing(question.id, true));
}

/// A paired phone signs in on a new socket, as after a lost connection.
pub async fn sign_in(
    server: &RemoteServer,
    pairing_token: &str,
    capabilities: Vec<nf_remote_proto::Capability>,
) -> Socket {
    let mut socket = connect(server, &server.pin()).await.expect("connect");
    let mut hello = test_hello();
    hello.capabilities = capabilities;
    send(&mut socket, "h-1", MessageBody::Hello(hello)).await;
    receive_type(&mut socket, "hello_ack").await;
    send(
        &mut socket,
        "a-1",
        MessageBody::Auth(nf_remote_proto::Auth {
            method: nf_remote_proto::AuthMethod::PairingToken,
            token: Some(pairing_token.to_string()),
            code: None,
            device_name: None,
        }),
    )
    .await;
    receive_type(&mut socket, "auth_ok").await;
    socket
}

pub async fn join_survey(socket: &mut Socket) {
    send(
        socket,
        "j-1",
        MessageBody::SurveyJoin(nf_remote_proto::SurveyJoin {
            survey_id: Some("srv_test".to_string()),
            role: SurveyRole::PhoneMic,
        }),
    )
    .await;
    receive_ack(socket, "survey_join").await;
}

/// Answer the desktop's next `mic_stream_request` with an ack.
pub async fn accept_stream(socket: &mut Socket) {
    let request = receive_type(socket, "mic_stream_request").await;
    send(
        socket,
        "c-ack",
        MessageBody::Ack(nf_remote_proto::Ack {
            reply_to: request.id,
            request_type: "mic_stream_request".to_string(),
            ok: true,
        }),
    )
    .await;
}

pub fn capture_request(point_id: &str) -> CaptureRequest {
    CaptureRequest {
        survey_id: "srv_test".to_string(),
        point_id: point_id.to_string(),
        duration_ms: 1000,
        sample_rate_hz: CAPTURE_SAMPLE_RATE_HZ,
        channels: 1,
        encoding: SampleEncoding::F32le,
        max_chunk_bytes: 65_536,
        output_route: None,
    }
}

/// Wait up to 3 s until `done` holds.
pub async fn wait_until(what: &str, done: impl Fn() -> bool) {
    for _ in 0..300 {
        if done() {
            return;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    panic!("never happened: {what}");
}

/// Wait up to `limit` until the server closes `socket`.
pub async fn wait_for_close(socket: &mut Socket, limit: Duration) {
    let closed = tokio::time::timeout(limit, async {
        loop {
            match socket.next().await {
                None | Some(Err(_)) => break,
                Some(Ok(WsMessage::Close(_))) => break,
                Some(Ok(_)) => {}
            }
        }
    })
    .await
    .is_ok();
    assert!(closed, "socket stayed open past {limit:?}");
}

pub fn remote_view(
    revision: u64,
    view: nf_remote_proto::RemoteViewId,
    actions: Vec<nf_remote_proto::RemoteActionId>,
) -> nf_remote_proto::RemoteView {
    nf_remote_proto::RemoteView {
        survey_id: "srv_test".to_string(),
        revision,
        view,
        actions,
        data: serde_json::json!({}),
    }
}

pub fn remote_action(revision: u64, action: nf_remote_proto::RemoteActionId) -> MessageBody {
    MessageBody::RemoteAction(nf_remote_proto::RemoteAction {
        survey_id: "srv_test".to_string(),
        revision,
        action,
        value: None,
    })
}

pub fn position(survey_id: &str, x_m: f64) -> nf_remote_proto::PositionUpdate {
    nf_remote_proto::PositionUpdate {
        survey_id: survey_id.to_string(),
        x_m,
        y_m: 1.5,
        uncertainty_m: 0.2,
        tracking: nf_remote_proto::Tracking::Ok,
        still: false,
        band: Some(nf_remote_proto::LocateBand::B),
    }
}

/// Read whatever the server sends for `window`, panicking on `type_name`.
pub async fn assert_no_type(socket: &mut Socket, type_name: &str, window: Duration) {
    let deadline = tokio::time::Instant::now() + window;
    loop {
        match tokio::time::timeout_at(deadline, socket.next()).await {
            Ok(Some(Ok(WsMessage::Text(text)))) => {
                let message = Message::parse_json(text.as_str()).expect("server message validates");
                assert_ne!(
                    message.body.type_name(),
                    type_name,
                    "unexpected {type_name}: {message:?}"
                );
            }
            Ok(Some(Ok(_))) => {}
            Ok(Some(Err(_))) | Ok(None) => return,
            Err(_) => return,
        }
    }
}
