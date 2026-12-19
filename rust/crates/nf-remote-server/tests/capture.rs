//! Capture survey round trips against the loopback server.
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

use base64::Engine as _;
use common::*;
use nf_remote_proto::{
    CaptureReady, CaptureResult, CaptureUpload, ErrorCode, Message, MessageBody, SetVolume,
    SurveyEndReason, SurveyRole, PROTOCOL_VERSION,
};

#[tokio::test]
async fn pair_control_and_three_chunk_capture_round_trip() {
    let (server, backend, dir) = start_server("round-trip").await;
    let ticket = server.start_pairing().expect("pairing armed");
    assert_eq!(ticket.code.len(), 6);
    assert!(ticket.code.bytes().all(|byte| byte.is_ascii_digit()));
    assert!(ticket.token.len() >= 43);
    let uri = server.pairing_uri(&ticket);
    assert!(uri.starts_with("neutrafi://pair?v=1&host=127.0.0.1&port="));
    assert!(uri.contains("fp=sha256%3A"));

    let mut socket = connect(&server, &server.pin())
        .await
        .expect("pinned TLS connect");

    send(
        &mut socket,
        "c-1",
        MessageBody::Hello(nf_remote_proto::Hello {
            client_name: "Test Phone".to_string(),
            client_version: "1.0.0".to_string(),
            platform: nf_remote_proto::Platform::Other,
            capabilities: vec![
                nf_remote_proto::Capability::Control,
                nf_remote_proto::Capability::SurveyMic,
            ],
        }),
    )
    .await;
    let hello_ack = receive(&mut socket).await;
    match hello_ack.body {
        MessageBody::HelloAck(ack) => {
            assert_eq!(ack.protocol_version, PROTOCOL_VERSION);
            assert_eq!(ack.desktop_name, "Studio Mac");
            assert!(ack
                .auth_methods
                .contains(&nf_remote_proto::AuthMethod::PairingToken));
            assert!(ack
                .capabilities
                .contains(&nf_remote_proto::Capability::SwitchOutput));
        }
        other => panic!("expected hello_ack, got {other:?}"),
    }

    send(
        &mut socket,
        "c-2",
        MessageBody::Auth(nf_remote_proto::Auth {
            method: nf_remote_proto::AuthMethod::PairingToken,
            token: Some(ticket.token.clone()),
            code: None,
            device_name: Some("Test Phone".to_string()),
        }),
    )
    .await;
    let auth_ok = receive(&mut socket).await;
    match auth_ok.body {
        MessageBody::AuthOk(ack) => {
            assert!(
                ack.pairing_token.is_some(),
                "first pairing returns a long-lived token"
            );
            assert!(ack.expires_in_sec >= 60);
        }
        other => panic!("expected auth_ok, got {other:?}"),
    }
    let initial = receive(&mut socket).await;
    match initial.body {
        MessageBody::State(state) => {
            assert_eq!(state.volume, 50.0);
            assert!(state.seq >= 1);
        }
        other => panic!("expected state, got {other:?}"),
    }
    assert_eq!(server.devices().unwrap().len(), 1);

    send(
        &mut socket,
        "c-3",
        MessageBody::SetVolume(SetVolume { volume: 68.0 }),
    )
    .await;
    let ack = receive(&mut socket).await;
    match ack.body {
        MessageBody::Ack(ack) => {
            assert_eq!(ack.reply_to, "c-3");
            assert_eq!(ack.request_type, "set_volume");
            assert!(ack.ok);
        }
        other => panic!("expected ack, got {other:?}"),
    }
    let state = receive(&mut socket).await;
    match state.body {
        MessageBody::State(state) => assert_eq!(state.volume, 68.0),
        other => panic!("expected state, got {other:?}"),
    }
    assert!(backend.calls().contains(&"set_volume:68".to_string()));

    send(
        &mut socket,
        "c-4",
        MessageBody::SurveyJoin(nf_remote_proto::SurveyJoin {
            survey_id: Some("srv_test".to_string()),
            role: SurveyRole::PhoneMic,
        }),
    )
    .await;
    let join_ack = receive(&mut socket).await;
    assert!(matches!(join_ack.body, MessageBody::Ack(_)));
    let guidance = receive_type(&mut socket, "position_guidance").await;
    match guidance.body {
        MessageBody::PositionGuidance(guidance) => {
            assert_eq!(guidance.point_index, 1);
            assert_eq!(guidance.guidance.text, "Move 30 cm right");
        }
        other => panic!("expected guidance, got {other:?}"),
    }
    let request = receive_type(&mut socket, "capture_request").await;
    let request = match request.body {
        MessageBody::CaptureRequest(request) => request,
        other => panic!("expected capture_request, got {other:?}"),
    };
    assert_eq!(request.sample_rate_hz, 48_000);

    // Three contiguous chunks, each with a sine and a per-chunk SHA-256.
    let chunks: Vec<Vec<f32>> = (0..3)
        .map(|chunk| {
            (0..16_000)
                .map(|index| {
                    let t = (chunk * 16_000 + index) as f32 / 48_000.0;
                    (2.0 * std::f32::consts::PI * 440.0 * t).sin() * 0.2
                })
                .collect()
        })
        .collect();
    let mut all_bytes = Vec::new();
    for (sequence, chunk) in chunks.iter().enumerate() {
        let bytes = float_bytes(chunk);
        all_bytes.extend_from_slice(&bytes);
        send(
            &mut socket,
            &format!("c-up-{sequence}"),
            MessageBody::CaptureUpload(CaptureUpload {
                survey_id: "srv_test".to_string(),
                point_id: "pt_001".to_string(),
                sequence: sequence as u64,
                sample_count: chunk.len() as u32,
                pcm_base64: base64::engine::general_purpose::STANDARD.encode(&bytes),
                sha256: sha256_hex(&bytes),
                final_chunk: sequence == 2,
                captured_at_ms: None,
            }),
        )
        .await;
    }
    let upload_ack = receive_ack(&mut socket, "capture_upload").await;
    assert!(matches!(upload_ack.body, MessageBody::Ack(_)));
    let result = receive_type(&mut socket, "capture_result").await;
    match result.body {
        MessageBody::CaptureResult(result) => {
            assert!(result.accepted);
            assert_eq!(result.survey_id, "srv_test");
        }
        other => panic!("expected capture_result, got {other:?}"),
    }
    let captured = backend
        .captured
        .lock()
        .unwrap()
        .clone()
        .expect("capture reached backend");
    assert_eq!(captured.samples.len(), 48_000);
    assert_eq!(captured.sha256, sha256_hex(&all_bytes));
    assert_eq!(
        sha256_hex(&float_bytes(&captured.samples)),
        sha256_hex(&all_bytes),
        "reassembled f32 samples are byte-identical"
    );

    let _ = receive_type(&mut socket, "state").await;
    server.shutdown();
    let _ = std::fs::remove_dir_all(dir);
}

#[tokio::test]
async fn capture_ready_starts_playback_and_the_upload_still_completes() {
    let (server, backend, dir) = start_server("capture-ready").await;
    let ticket = server.start_pairing().expect("pairing armed");
    let mut socket = connect(&server, &server.pin())
        .await
        .expect("pinned TLS connect");
    send(
        &mut socket,
        "c-1",
        MessageBody::Hello(nf_remote_proto::Hello {
            client_name: "Test Phone".to_string(),
            client_version: "1.0.0".to_string(),
            platform: nf_remote_proto::Platform::Other,
            capabilities: vec![
                nf_remote_proto::Capability::Control,
                nf_remote_proto::Capability::SurveyMic,
            ],
        }),
    )
    .await;
    assert!(matches!(
        receive(&mut socket).await.body,
        MessageBody::HelloAck(_)
    ));
    send(
        &mut socket,
        "c-2",
        MessageBody::Auth(nf_remote_proto::Auth {
            method: nf_remote_proto::AuthMethod::PairingToken,
            token: Some(ticket.token),
            code: None,
            device_name: None,
        }),
    )
    .await;
    assert!(matches!(
        receive(&mut socket).await.body,
        MessageBody::AuthOk(_)
    ));
    assert!(matches!(
        receive(&mut socket).await.body,
        MessageBody::State(_)
    ));
    send(
        &mut socket,
        "c-3",
        MessageBody::SurveyJoin(nf_remote_proto::SurveyJoin {
            survey_id: Some("srv_test".to_string()),
            role: SurveyRole::PhoneMic,
        }),
    )
    .await;
    assert!(matches!(
        receive(&mut socket).await.body,
        MessageBody::Ack(_)
    ));
    assert!(matches!(
        receive_type(&mut socket, "position_guidance").await.body,
        MessageBody::PositionGuidance(_)
    ));
    assert!(matches!(
        receive_type(&mut socket, "capture_request").await.body,
        MessageBody::CaptureRequest(_)
    ));

    // The phone starts recording and tells the desktop it may play the sweep.
    send(
        &mut socket,
        "c-4",
        MessageBody::CaptureReady(CaptureReady {
            survey_id: "srv_test".to_string(),
            point_id: "pt_001".to_string(),
            captured_at_ms: Some(1_790_000_000_123),
        }),
    )
    .await;
    let ready_ack = receive_ack(&mut socket, "capture_ready").await;
    assert!(matches!(ready_ack.body, MessageBody::Ack(_)));
    assert_eq!(
        backend.ready.lock().unwrap().as_slice(),
        &[("srv_test".to_string(), "pt_001".to_string())]
    );

    // A wrong point is refused rather than starting a second sweep.
    send(
        &mut socket,
        "c-5",
        MessageBody::CaptureReady(CaptureReady {
            survey_id: "srv_test".to_string(),
            point_id: "pt_002".to_string(),
            captured_at_ms: None,
        }),
    )
    .await;
    let rejected = receive(&mut socket).await;
    match rejected.body {
        MessageBody::Error(error) => assert_eq!(error.code, ErrorCode::CaptureRejected),
        other => panic!("expected capture_rejected, got {other:?}"),
    }

    let samples = vec![0.0_f32; 48_000];
    let all_bytes = float_bytes(&samples);
    let chunk_samples = 16_000;
    for (sequence, chunk) in samples.chunks(chunk_samples).enumerate() {
        let bytes = float_bytes(chunk);
        send(
            &mut socket,
            &format!("c-up-{sequence}"),
            MessageBody::CaptureUpload(CaptureUpload {
                survey_id: "srv_test".to_string(),
                point_id: "pt_001".to_string(),
                sequence: sequence as u64,
                sample_count: chunk.len() as u32,
                pcm_base64: base64::engine::general_purpose::STANDARD.encode(&bytes),
                sha256: sha256_hex(&bytes),
                final_chunk: sequence == 2,
                captured_at_ms: None,
            }),
        )
        .await;
    }
    let upload_ack = receive_ack(&mut socket, "capture_upload").await;
    assert!(matches!(upload_ack.body, MessageBody::Ack(_)));
    let result = receive_type(&mut socket, "capture_result").await;
    assert!(matches!(
        result.body,
        MessageBody::CaptureResult(CaptureResult { accepted: true, .. })
    ));
    let captured = backend
        .captured
        .lock()
        .unwrap()
        .clone()
        .expect("capture reached the backend");
    assert_eq!(captured.samples.len(), 48_000);
    assert_eq!(captured.sha256, sha256_hex(&all_bytes));

    server.shutdown();
    let _ = std::fs::remove_dir_all(dir);
}

#[tokio::test]
async fn survey_ended_is_a_valid_server_event() {
    // Keeps the `SurveyEndReason` import exercised by a validation check; the
    // server only emits survey_ended when a backend asks for it in a future
    // iteration.
    let message = Message::new(
        "s-1",
        MessageBody::SurveyEnded(nf_remote_proto::SurveyEnded {
            survey_id: "srv_test".to_string(),
            reason: SurveyEndReason::Completed,
        }),
    );
    assert!(message.to_json().is_ok());
}
