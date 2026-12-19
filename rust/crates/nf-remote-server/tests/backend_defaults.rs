//! Backends that leave survey, capture, mic and remote methods to the trait
//! defaults: the refusals the protocol server reports for them.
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
use futures_util::SinkExt;
use nf_remote_proto::{
    Capability, CaptureUpload, ErrorCode, MessageBody, MicStreamRequest, PhoneLog, RemoteActionId,
    StreamPurpose, SurveyJoin, SurveyRole, SwitchOutput,
};
use std::sync::Arc;
use std::time::Duration;

#[tokio::test]
async fn default_backend_refuses_output_switch_phone_log_and_survey_join() {
    let (server, dir) = start_with("defaults-plain", Arc::new(Plain), |_| {}).await;
    let ticket = server.start_pairing().expect("pairing armed");
    let (mut socket, _, _, _) =
        pair_phone(&server, &ticket, "Plain", vec![Capability::Control]).await;

    send(
        &mut socket,
        "o-1",
        MessageBody::SwitchOutput(SwitchOutput {
            device_id: "dev-x".to_string(),
        }),
    )
    .await;
    let error = next_error(&mut socket).await;
    assert_eq!(error.code, ErrorCode::NotAvailable);
    assert_eq!(error.details.expect("details")["deviceId"], "dev-x");

    send(
        &mut socket,
        "l-1",
        MessageBody::PhoneLog(PhoneLog {
            text: "log line".to_string(),
        }),
    )
    .await;
    let error = next_error(&mut socket).await;
    assert_eq!(error.code, ErrorCode::NotAvailable);
    assert_eq!(error.message, "This desktop does not keep phone logs.");

    send(
        &mut socket,
        "j-1",
        MessageBody::SurveyJoin(SurveyJoin {
            survey_id: None,
            role: SurveyRole::PhoneMic,
        }),
    )
    .await;
    let error = next_error(&mut socket).await;
    assert_eq!(error.code, ErrorCode::SurveyNotActive);
    assert!(error.retryable);
    assert_eq!(server.joined_phones(), 0);
    server.shutdown();
    let _ = std::fs::remove_dir_all(dir);
}

#[tokio::test]
async fn default_survey_methods_refuse_a_sweep_and_its_capture() {
    let (server, dir) = start_with("defaults-joining", Arc::new(Joining), |_| {}).await;
    let ticket = server.start_pairing().expect("pairing armed");
    let (mut socket, _, _, _) =
        pair_phone(&server, &ticket, "Joining", vec![Capability::SurveyMic]).await;
    send(
        &mut socket,
        "j-1",
        MessageBody::SurveyJoin(SurveyJoin {
            survey_id: Some("srv_test".to_string()),
            role: SurveyRole::PhoneMic,
        }),
    )
    .await;
    receive_ack(&mut socket, "survey_join").await;

    send(
        &mut socket,
        "r-1",
        MessageBody::CaptureReady(nf_remote_proto::CaptureReady {
            survey_id: "srv_test".to_string(),
            point_id: "pt_001".to_string(),
            captured_at_ms: None,
        }),
    )
    .await;
    let error = next_error(&mut socket).await;
    assert_eq!(error.code, ErrorCode::NotAvailable);
    assert_eq!(error.message, "This desktop cannot play a survey sweep.");

    // The join and capture-ready succeeded for the phone; the default
    // capture_complete refuses the upload.
    let bytes: Vec<u8> = vec![0; 64];
    send(
        &mut socket,
        "u-1",
        MessageBody::CaptureUpload(CaptureUpload {
            survey_id: "srv_test".to_string(),
            point_id: "pt_001".to_string(),
            sequence: 0,
            sample_count: 16,
            pcm_base64: base64_of(&bytes),
            sha256: sha256_hex(&bytes),
            final_chunk: true,
            captured_at_ms: None,
        }),
    )
    .await;
    let error = next_error(&mut socket).await;
    assert_eq!(error.code, ErrorCode::CaptureRejected);
    assert_eq!(
        error.message,
        "This desktop is not accepting survey captures."
    );
    server.shutdown();
    let _ = std::fs::remove_dir_all(dir);
}

fn base64_of(bytes: &[u8]) -> String {
    use base64::Engine as _;
    base64::engine::general_purpose::STANDARD.encode(bytes)
}

#[tokio::test]
async fn default_mic_and_remote_hooks_run_without_replies() {
    let (server, dir) = start_with("defaults-mic", Arc::new(Joining), |_| {}).await;
    let ticket = server.start_pairing().expect("pairing armed");
    let (mut socket, _, _, _) = pair_phone(
        &server,
        &ticket,
        "Mic",
        vec![
            Capability::SurveyMic,
            Capability::MicStream,
            Capability::Motion,
            Capability::RemoteActions,
        ],
    )
    .await;
    send(
        &mut socket,
        "j-1",
        MessageBody::SurveyJoin(SurveyJoin {
            survey_id: Some("srv_test".to_string()),
            role: SurveyRole::PhoneMic,
        }),
    )
    .await;
    receive_ack(&mut socket, "survey_join").await;

    // Default started / chunk / ended hooks: the stream still runs its course.
    let stream_no = server
        .request_mic_stream("srv_test", StreamPurpose::Locate, 480, 60)
        .expect("request");
    let request = receive_type(&mut socket, "mic_stream_request").await;
    match request.body {
        MessageBody::MicStreamRequest(MicStreamRequest { stream_no: n, .. }) => {
            assert_eq!(n, stream_no);
        }
        other => panic!("expected mic_stream_request, got {other:?}"),
    }
    send(
        &mut socket,
        "c-ack",
        MessageBody::Ack(nf_remote_proto::Ack {
            reply_to: request.id.clone(),
            request_type: "mic_stream_request".to_string(),
            ok: true,
        }),
    )
    .await;
    socket.send(frame(stream_no, 0, 480, true)).await.unwrap();
    // The final frame ended the stream, so another frame is refused.
    socket
        .send(frame(stream_no, 480, 480, false))
        .await
        .unwrap();
    let error = next_error(&mut socket).await;
    assert_eq!(error.message, "Binary frames need an open mic stream.");

    // Default motion hook: the state is accepted and nothing is sent back.
    send(
        &mut socket,
        "mo-1",
        MessageBody::MotionState(nf_remote_proto::MotionState {
            survey_id: "srv_test".to_string(),
            still: true,
        }),
    )
    .await;
    assert_no_type(&mut socket, "error", Duration::from_millis(40)).await;

    // Default remote-action hook: an offered action reaches the trait default.
    server
        .publish_remote_view(remote_view(
            1,
            nf_remote_proto::RemoteViewId::Measure,
            vec![RemoteActionId::StartCapture],
        ))
        .expect("view");
    send(
        &mut socket,
        "a-1",
        remote_action(1, RemoteActionId::StartCapture),
    )
    .await;
    let error = next_error(&mut socket).await;
    assert_eq!(error.code, ErrorCode::NotAvailable);
    assert_eq!(
        error.message,
        "This desktop does not take remote actions yet."
    );

    // Default phone-left hook: the last joined phone leaves without trouble.
    drop(socket);
    for _ in 0..200 {
        if server.joined_phones() == 0 {
            break;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    assert_eq!(server.joined_phones(), 0);
    server.shutdown();
    let _ = std::fs::remove_dir_all(dir);
}

#[tokio::test]
async fn internal_backend_error_is_retryable_and_keeps_its_message() {
    let error = nf_remote_server::BackendError::internal("disk is full");
    assert_eq!(error.code, ErrorCode::Internal);
    assert!(error.retryable);
    assert_eq!(error.message, "disk is full");
    assert!(error.details.is_none());
    let profile = nf_remote_server::profile_not_available("prf_x");
    assert_eq!(profile.code, ErrorCode::NotAvailable);
    assert_eq!(profile.details.expect("details")["profileId"], "prf_x");
}
