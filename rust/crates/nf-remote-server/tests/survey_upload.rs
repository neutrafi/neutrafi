//! Capture upload checks: encoding, lengths, hashes, sequencing, duration and
//! the outcome the desktop sends back.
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
    Capability, CaptureRequest, CaptureUpload, ErrorCode, MessageBody, PositionGuidance,
    SampleEncoding, SurveyEndReason, SurveyEnded,
};
use nf_remote_server::{BackendError, CaptureOutcome, CapturedPoint, RemoteBackend};

fn samples(count: usize, value: f32) -> Vec<f32> {
    vec![value; count]
}

fn upload(sequence: u64, samples: &[f32], final_chunk: bool) -> CaptureUpload {
    let bytes = float_bytes(samples);
    CaptureUpload {
        survey_id: "srv_test".to_string(),
        point_id: "pt_001".to_string(),
        sequence,
        sample_count: samples.len() as u32,
        pcm_base64: base64::engine::general_purpose::STANDARD.encode(&bytes),
        sha256: sha256_hex(&bytes),
        final_chunk,
        captured_at_ms: None,
    }
}

async fn send_upload(socket: &mut Socket, id: &str, body: CaptureUpload) {
    send(socket, id, MessageBody::CaptureUpload(body)).await;
}

async fn next_error_for(socket: &mut Socket) -> nf_remote_proto::ErrorPayload {
    next_error(socket).await
}

/// Read until the ack for `reply_to`, failing on any error on the way.
async fn expect_ack_for(socket: &mut Socket, reply_to: &str) {
    for _ in 0..24 {
        match receive(socket).await.body {
            MessageBody::Ack(ack) if ack.reply_to == reply_to => return,
            MessageBody::Error(error) => panic!("unexpected error: {error:?}"),
            _ => {}
        }
    }
    panic!("never received ack for {reply_to}");
}

/// Three contiguous chunks of `per_chunk` samples each; the last is final.
async fn send_capture(socket: &mut Socket, per_chunk: usize, chunks: usize) {
    for sequence in 0..chunks {
        let last = sequence + 1 == chunks;
        send_upload(
            socket,
            &format!("u-{sequence}"),
            upload(sequence as u64, &samples(per_chunk, 0.1), last),
        )
        .await;
    }
}

#[tokio::test]
async fn upload_for_another_survey_or_bad_base64_is_refused() {
    let (server, _backend, dir) = start_server("upload-fields").await;
    let (mut socket, _) = joined_phone(&server, vec![Capability::SurveyMic]).await;

    let mut other = upload(0, &samples(4, 0.1), false);
    other.survey_id = "srv_other".to_string();
    send_upload(&mut socket, "u-1", other).await;
    let error = next_error_for(&mut socket).await;
    assert_eq!(error.code, ErrorCode::InvalidArgument);
    assert_eq!(error.reply_to.as_deref(), Some("u-1"));
    assert_eq!(error.details.expect("details")["surveyId"], "srv_other");

    let mut bad = upload(0, &samples(4, 0.1), false);
    bad.pcm_base64 = "***not base64***".to_string();
    send_upload(&mut socket, "u-2", bad).await;
    let error = next_error_for(&mut socket).await;
    assert_eq!(error.code, ErrorCode::InvalidArgument);
    assert_eq!(error.message, "pcmBase64 is not valid standard base64.");
    assert_eq!(error.details.expect("details")["field"], "pcmBase64");
    server.shutdown();
    let _ = std::fs::remove_dir_all(dir);
}

#[tokio::test]
async fn chunk_length_must_match_sample_count_and_the_chunk_limit() {
    let (server, _backend, dir) = start_server("upload-length").await;
    let (mut socket, _) = joined_phone(&server, vec![Capability::SurveyMic]).await;

    // Four samples are 16 bytes; a count of two promises 8.
    let mut short = upload(0, &samples(4, 0.1), false);
    short.sample_count = 2;
    send_upload(&mut socket, "u-1", short).await;
    let error = next_error_for(&mut socket).await;
    assert_eq!(error.code, ErrorCode::InvalidArgument);
    assert_eq!(
        error.message,
        "The capture chunk length does not match sampleCount or maxChunkBytes."
    );

    // 16 385 samples are 65 540 bytes, one sample past the 65 536 byte limit
    // from capture_request.
    send_upload(&mut socket, "u-2", upload(0, &samples(16_385, 0.1), false)).await;
    let error = next_error_for(&mut socket).await;
    assert_eq!(
        error.message,
        "The capture chunk length does not match sampleCount or maxChunkBytes."
    );
    assert_eq!(error.details.expect("details")["field"], "pcmBase64");
    server.shutdown();
    let _ = std::fs::remove_dir_all(dir);
}

#[tokio::test]
async fn chunk_sha256_must_match_its_bytes() {
    let (server, backend, dir) = start_server("upload-sha").await;
    let (mut socket, _) = joined_phone(&server, vec![Capability::SurveyMic]).await;

    let mut wrong = upload(0, &samples(16_000, 0.1), false);
    wrong.sha256 = "0".repeat(64);
    send_upload(&mut socket, "u-1", wrong).await;
    let error = next_error_for(&mut socket).await;
    assert_eq!(error.code, ErrorCode::InvalidArgument);
    assert_eq!(
        error.message,
        "The capture chunk SHA-256 does not match its bytes."
    );
    assert_eq!(error.details.expect("details")["field"], "sha256");

    // The refused chunk left nothing pending: a full capture still completes.
    send_capture(&mut socket, 16_000, 3).await;
    receive_ack(&mut socket, "capture_upload").await;
    let result = receive_type(&mut socket, "capture_result").await;
    assert!(matches!(result.body, MessageBody::CaptureResult(_)));
    assert_eq!(
        backend
            .captured
            .lock()
            .unwrap()
            .as_ref()
            .unwrap()
            .samples
            .len(),
        48_000
    );
    server.shutdown();
    let _ = std::fs::remove_dir_all(dir);
}

#[tokio::test]
async fn out_of_order_chunk_drops_the_pending_capture() {
    let (server, backend, dir) = start_server("upload-order").await;
    let (mut socket, _) = joined_phone(&server, vec![Capability::SurveyMic]).await;

    send_upload(&mut socket, "u-1", upload(1, &samples(16_000, 0.1), false)).await;
    let error = next_error_for(&mut socket).await;
    assert_eq!(error.code, ErrorCode::InvalidArgument);
    assert_eq!(
        error.message,
        "Capture chunks must arrive in contiguous sequence order."
    );
    assert_eq!(error.details.expect("details")["field"], "sequence");

    send_capture(&mut socket, 16_000, 3).await;
    receive_ack(&mut socket, "capture_upload").await;
    assert_eq!(
        backend
            .captured
            .lock()
            .unwrap()
            .as_ref()
            .unwrap()
            .samples
            .len(),
        48_000
    );
    server.shutdown();
    let _ = std::fs::remove_dir_all(dir);
}

#[tokio::test]
async fn a_refused_chunk_makes_the_capture_restart_at_sequence_zero() {
    let (server, backend, dir) = start_server("upload-restart").await;
    let (mut socket, _) = joined_phone(&server, vec![Capability::SurveyMic]).await;

    send_upload(&mut socket, "u-0", upload(0, &samples(16_000, 0.1), false)).await;
    send_upload(&mut socket, "u-2", upload(2, &samples(16_000, 0.1), false)).await;
    let error = next_error_for(&mut socket).await;
    assert_eq!(error.reply_to.as_deref(), Some("u-2"));
    // Chunk 0 was dropped with the refused chunk, so chunk 1 cannot follow it.
    send_upload(&mut socket, "u-1", upload(1, &samples(16_000, 0.1), false)).await;
    let error = next_error_for(&mut socket).await;
    assert_eq!(error.reply_to.as_deref(), Some("u-1"));
    assert_eq!(
        error.message,
        "Capture chunks must arrive in contiguous sequence order."
    );

    send_capture(&mut socket, 16_000, 3).await;
    expect_ack_for(&mut socket, "u-2").await;
    assert_eq!(
        backend
            .captured
            .lock()
            .unwrap()
            .as_ref()
            .unwrap()
            .samples
            .len(),
        48_000
    );
    server.shutdown();
    let _ = std::fs::remove_dir_all(dir);
}

#[tokio::test]
async fn identical_duplicate_chunk_is_ignored_without_a_reply() {
    let (server, backend, dir) = start_server("upload-dup").await;
    let (mut socket, _) = joined_phone(&server, vec![Capability::SurveyMic]).await;

    let first = upload(0, &samples(16_000, 0.1), false);
    send_upload(&mut socket, "u-0", first.clone()).await;
    send_upload(&mut socket, "u-0-again", first).await;
    send_upload(&mut socket, "u-1", upload(1, &samples(16_000, 0.1), false)).await;
    send_upload(&mut socket, "u-2", upload(2, &samples(16_000, 0.1), true)).await;

    // The duplicate drew no error: the first reply that is not guidance is
    // the final ack.
    expect_ack_for(&mut socket, "u-2").await;
    assert_eq!(
        backend
            .captured
            .lock()
            .unwrap()
            .as_ref()
            .unwrap()
            .samples
            .len(),
        48_000,
        "the duplicate was not counted twice"
    );
    server.shutdown();
    let _ = std::fs::remove_dir_all(dir);
}

#[tokio::test]
async fn duplicate_chunk_with_other_bytes_is_refused() {
    let (server, backend, dir) = start_server("upload-dup-diff").await;
    let (mut socket, _) = joined_phone(&server, vec![Capability::SurveyMic]).await;

    send_upload(&mut socket, "u-0", upload(0, &samples(16_000, 0.1), false)).await;
    send_upload(
        &mut socket,
        "u-0-b",
        upload(0, &samples(16_000, 0.9), false),
    )
    .await;
    let error = next_error_for(&mut socket).await;
    assert_eq!(error.code, ErrorCode::InvalidArgument);
    assert_eq!(error.reply_to.as_deref(), Some("u-0-b"));
    assert_eq!(
        error.message,
        "A duplicate capture chunk had a different SHA-256."
    );
    assert_eq!(error.details.expect("details")["field"], "sequence");

    // The refused duplicate dropped the capture, so it restarts at chunk 0.
    send_capture(&mut socket, 16_000, 3).await;
    expect_ack_for(&mut socket, "u-2").await;
    assert_eq!(
        backend
            .captured
            .lock()
            .unwrap()
            .as_ref()
            .unwrap()
            .samples
            .len(),
        48_000
    );
    server.shutdown();
    let _ = std::fs::remove_dir_all(dir);
}

#[tokio::test]
async fn final_capture_length_is_checked_against_the_request_within_one_percent() {
    let (server, backend, dir) = start_server("upload-duration").await;
    let (mut socket, _) = joined_phone(&server, vec![Capability::SurveyMic]).await;

    // 47 519 samples is 481 short of 48 000: beyond the 1 % tolerance.
    send_upload(&mut socket, "u-0", upload(0, &samples(15_840, 0.1), false)).await;
    send_upload(&mut socket, "u-1", upload(1, &samples(15_840, 0.1), false)).await;
    send_upload(&mut socket, "u-2", upload(2, &samples(15_839, 0.1), true)).await;
    let error = next_error_for(&mut socket).await;
    assert_eq!(error.code, ErrorCode::InvalidArgument);
    assert_eq!(error.reply_to.as_deref(), Some("u-2"));
    assert_eq!(
        error.message,
        "The capture duration does not match capture_request."
    );
    assert_eq!(error.details.expect("details")["field"], "sampleCount");
    assert!(backend.captured.lock().unwrap().is_none());

    // 48 480 samples is exactly 1 % over: accepted.
    send_capture(&mut socket, 16_160, 3).await;
    receive_ack(&mut socket, "capture_upload").await;
    assert_eq!(
        backend
            .captured
            .lock()
            .unwrap()
            .as_ref()
            .unwrap()
            .samples
            .len(),
        48_480
    );
    server.shutdown();
    let _ = std::fs::remove_dir_all(dir);
}

#[tokio::test]
async fn upload_chunks_are_rate_limited_per_connection() {
    let (server, _backend, dir) = start_server("upload-rate").await;
    let (mut socket, _) = joined_phone(&server, vec![Capability::SurveyMic]).await;

    // Each of these is refused for its survey id, but the limiter runs first.
    for index in 0..40 {
        let mut body = upload(0, &samples(4, 0.1), false);
        body.survey_id = "srv_other".to_string();
        send_upload(&mut socket, &format!("flood-{index}"), body).await;
    }
    let mut limited = 0;
    for _ in 0..40 {
        let error = next_error_for(&mut socket).await;
        match error.code {
            ErrorCode::RateLimited => {
                limited += 1;
                assert!(
                    error.details.expect("details")["retryAfterMs"]
                        .as_u64()
                        .unwrap()
                        > 0
                );
            }
            ErrorCode::InvalidArgument => {}
            other => panic!("unexpected {other:?}"),
        }
    }
    assert!(limited >= 1, "some chunks were rate limited");
    server.shutdown();
    let _ = std::fs::remove_dir_all(dir);
}

#[tokio::test]
async fn desktop_outcome_sends_guidance_next_request_and_survey_end() {
    let backend = Scripted::new(
        None,
        None,
        Some(Box::new({
            let inner = TestBackend::new();
            move |capture| {
                let mut outcome: CaptureOutcome = inner.capture_complete(capture)?;
                outcome.guidance = Some(guidance("srv_test", 2));
                outcome.capture_request = Some(CaptureRequest {
                    survey_id: "srv_test".to_string(),
                    point_id: "pt_002".to_string(),
                    duration_ms: 1000,
                    sample_rate_hz: nf_remote_proto::CAPTURE_SAMPLE_RATE_HZ,
                    channels: 1,
                    encoding: SampleEncoding::F32le,
                    max_chunk_bytes: 65_536,
                    output_route: None,
                });
                outcome.ended = Some(SurveyEnded {
                    survey_id: "srv_test".to_string(),
                    reason: SurveyEndReason::Completed,
                });
                Ok(outcome)
            }
        })),
    );
    let (server, dir) = start_with("upload-outcome", backend.clone(), |_| {}).await;
    let (mut socket, _) = joined_phone(&server, vec![Capability::SurveyMic]).await;
    send_capture(&mut socket, 16_000, 3).await;

    receive_ack(&mut socket, "capture_upload").await;
    let result = receive_type(&mut socket, "capture_result").await;
    assert!(matches!(result.body, MessageBody::CaptureResult(_)));
    let guided = receive_type(&mut socket, "position_guidance").await;
    match guided.body {
        MessageBody::PositionGuidance(PositionGuidance { point_index, .. }) => {
            assert_eq!(point_index, 2);
        }
        other => panic!("expected guidance, got {other:?}"),
    }
    let next = receive_type(&mut socket, "capture_request").await;
    match next.body {
        MessageBody::CaptureRequest(request) => assert_eq!(request.point_id, "pt_002"),
        other => panic!("expected capture_request, got {other:?}"),
    }
    let ended = receive_type(&mut socket, "survey_ended").await;
    assert!(matches!(ended.body, MessageBody::SurveyEnded(_)));

    // The phone has left the survey: its next state has no survey and a new
    // capture_ready is refused as not active.
    let state = receive_type(&mut socket, "state").await;
    match state.body {
        MessageBody::State(state) => assert!(state.survey.is_none()),
        other => panic!("expected state, got {other:?}"),
    }
    assert_eq!(
        server.joined_phones(),
        0,
        "the ended survey released the phone"
    );
    send(
        &mut socket,
        "r-1",
        MessageBody::CaptureReady(nf_remote_proto::CaptureReady {
            survey_id: "srv_test".to_string(),
            point_id: "pt_002".to_string(),
            captured_at_ms: None,
        }),
    )
    .await;
    let error = next_error_for(&mut socket).await;
    assert_eq!(error.code, ErrorCode::SurveyNotActive);
    server.shutdown();
    let _ = std::fs::remove_dir_all(dir);
}

#[tokio::test]
async fn refused_capture_reports_the_backend_error_on_the_final_chunk() {
    let backend = Scripted::new(
        None,
        None,
        Some(Box::new(|_: CapturedPoint| {
            Err(BackendError::capture_rejected("The room was too noisy."))
        })),
    );
    let (server, dir) = start_with("upload-refused", backend, |_| {}).await;
    let (mut socket, _) = joined_phone(&server, vec![Capability::SurveyMic]).await;
    send_capture(&mut socket, 16_000, 3).await;

    let error = next_error_for(&mut socket).await;
    assert_eq!(error.code, ErrorCode::CaptureRejected);
    assert_eq!(error.message, "The room was too noisy.");
    assert_eq!(error.reply_to.as_deref(), Some("u-2"));
    assert!(error.retryable);
    server.shutdown();
    let _ = std::fs::remove_dir_all(dir);
}

#[tokio::test]
async fn an_upload_longer_than_the_request_is_refused_before_it_ends() {
    let (server, _backend, dir) = start_server("upload-endless").await;
    let (mut socket, _) = joined_phone(&server, vec![Capability::SurveyMic]).await;

    // 1 s was asked for: 48 000 samples. None of these chunks is the last.
    for sequence in 0..3 {
        let body = upload(sequence, &samples(16_384, 0.1), false);
        send_upload(&mut socket, &format!("u-{sequence}"), body).await;
    }
    let error = tokio::time::timeout(
        std::time::Duration::from_secs(3),
        next_error_for(&mut socket),
    )
    .await
    .expect("an upload without an end keeps growing in memory");
    assert_eq!(error.code, ErrorCode::InvalidArgument);
    assert_eq!(error.reply_to.as_deref(), Some("u-2"));
    server.shutdown();
    let _ = std::fs::remove_dir_all(dir);
}

#[tokio::test]
async fn uploading_a_capture_leaves_room_for_commands() {
    let (server, _backend, dir) = start_server("upload-budget").await;
    let (mut socket, _) = joined_phone(&server, vec![Capability::SurveyMic]).await;
    for sequence in 0..30 {
        let body = upload(sequence, &samples(100, 0.1), false);
        send_upload(&mut socket, &format!("u-{sequence}"), body).await;
    }
    for index in 0..30 {
        let mute = nf_remote_proto::SetMute { mute: true };
        send(
            &mut socket,
            &format!("m-{index}"),
            MessageBody::SetMute(mute),
        )
        .await;
    }
    expect_ack_for(&mut socket, "m-0").await;
    let mut acks = 1;
    while acks < 30 {
        match receive(&mut socket).await.body {
            MessageBody::Ack(_) => acks += 1,
            MessageBody::Error(error) => panic!("unexpected error: {error:?}"),
            _ => {}
        }
    }
    server.shutdown();
    let _ = std::fs::remove_dir_all(dir);
}
