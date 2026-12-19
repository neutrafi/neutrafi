//! Pairing windows, wrong codes and PIN checks.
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
use nf_remote_proto::{ErrorCode, MessageBody, SetVolume, StreamPurpose};

#[tokio::test]
async fn five_wrong_codes_invalidate_the_pairing_session() {
    let (server, _backend, dir) = start_server("wrong-code").await;
    let ticket = server.start_pairing().expect("pairing armed");
    let wrong = if ticket.code == "000000" {
        "111111"
    } else {
        "000000"
    };
    let mut socket = connect(&server, &server.pin())
        .await
        .expect("pinned TLS connect");
    send(
        &mut socket,
        "c-1",
        MessageBody::Hello(nf_remote_proto::Hello {
            client_name: "Guess Phone".to_string(),
            client_version: "1.0.0".to_string(),
            platform: nf_remote_proto::Platform::Other,
            capabilities: vec![],
        }),
    )
    .await;
    assert!(matches!(
        receive(&mut socket).await.body,
        MessageBody::HelloAck(_)
    ));

    for attempt in 0..5 {
        send(
            &mut socket,
            &format!("c-auth-{attempt}"),
            MessageBody::Auth(nf_remote_proto::Auth {
                method: nf_remote_proto::AuthMethod::PairingCode,
                token: None,
                code: Some(wrong.to_string()),
                device_name: None,
            }),
        )
        .await;
        let error = receive(&mut socket).await;
        match error.body {
            MessageBody::Error(error) => {
                assert_eq!(error.code, ErrorCode::PairingInvalid);
                assert!(!error.retryable);
                assert!(error.message.len() < 300);
            }
            other => panic!("expected pairing_invalid, got {other:?}"),
        }
    }
    assert!(
        server.pairing_status().is_none(),
        "session burned after five failures"
    );
    assert!(server.devices().unwrap().is_empty());

    server.shutdown();
    let _ = std::fs::remove_dir_all(dir);
}

#[tokio::test]
async fn leaving_the_survey_from_the_phone_ends_the_stream_and_stops_waiting() {
    use nf_remote_proto::Capability;
    let (server, backend, _dir) = start_server("survey-leave").await;
    let (mut socket, _session) = joined_phone(
        &server,
        vec![
            Capability::Control,
            Capability::SurveyMic,
            Capability::MicStream,
        ],
    )
    .await;
    let stream_no = server
        .request_mic_stream("srv_test", StreamPurpose::Locate, 480, 60)
        .expect("request stream");
    let request = receive_type(&mut socket, "mic_stream_request").await;
    send(
        &mut socket,
        "s-1",
        MessageBody::Ack(nf_remote_proto::Ack {
            reply_to: request.id.clone(),
            request_type: "mic_stream_request".to_string(),
            ok: true,
        }),
    )
    .await;
    assert_eq!(
        stream_events(&backend, 1).await[0],
        format!("started:srv_test:{stream_no}")
    );

    send(
        &mut socket,
        "l-1",
        MessageBody::SurveyLeave(nf_remote_proto::SurveyLeave {}),
    )
    .await;
    receive_ack(&mut socket, "survey_leave").await;
    assert_eq!(server.joined_phones(), 0);
    assert_eq!(
        stream_events(&backend, 2).await[1],
        format!("ended:srv_test:{stream_no}:disconnected")
    );
    assert_eq!(backend.left.lock().unwrap().as_slice(), ["srv_test"]);

    // The socket stays open for control commands.
    send(
        &mut socket,
        "c-1",
        MessageBody::SetVolume(SetVolume { volume: 42.0 }),
    )
    .await;
    let ack = receive_ack(&mut socket, "set_volume").await;
    assert!(matches!(ack.body, MessageBody::Ack(_)));
    assert!(backend.calls().contains(&"set_volume:42".to_string()));
}

#[tokio::test]
async fn a_wrong_or_missing_pin_is_rejected_before_any_message() {
    let (server, _backend, dir) = start_server("pin").await;
    let wrong_pin = format!("sha256:{}", "0".repeat(64));
    let result = connect(&server, &wrong_pin).await;
    assert!(
        result.is_err(),
        "a non-matching leaf pin must fail the TLS handshake"
    );
    let exposes = format!("{:?}", result.err().unwrap());
    assert!(exposes.contains("TLS"), "unexpected error: {exposes}");

    server.shutdown();
    let _ = std::fs::remove_dir_all(dir);
}
