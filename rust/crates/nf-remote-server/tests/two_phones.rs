//! Two different phones in one survey: only the one that joined last is the
//! microphone, the other one stays connected as a remote.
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
use futures_util::SinkExt;
use nf_remote_proto::{
    Capability, CaptureReady, CaptureUpload, ErrorCode, MessageBody, MicStreamStop, SetVolume,
    StreamPurpose,
};
use std::time::Duration;

fn capabilities() -> Vec<Capability> {
    vec![
        Capability::Control,
        Capability::SurveyMic,
        Capability::MicStream,
    ]
}

const QUIET: Duration = Duration::from_millis(400);

#[tokio::test]
async fn only_the_phone_that_joined_last_streams() {
    let (server, backend, dir) = start_server("two-stream").await;
    let (mut remote, _) = joined_phone(&server, capabilities()).await;
    let (mut mic, _) = joined_phone(&server, capabilities()).await;
    let stream_no = server
        .request_mic_stream("srv_test", StreamPurpose::Locate, 480, 60)
        .expect("request");
    accept_stream(&mut mic).await;
    assert_no_type(&mut remote, "mic_stream_request", QUIET).await;
    mic.send(frame(stream_no, 0, 480, false)).await.unwrap();

    // Neither audio nor an end from the other phone counts, final or not.
    for last in [false, true] {
        let stray = frame(stream_no, 480, 480, last);
        remote.send(stray).await.unwrap();
        assert_eq!(
            next_error(&mut remote).await.code,
            ErrorCode::InvalidArgument
        );
    }
    send(
        &mut remote,
        "s-1",
        MessageBody::MicStreamStop(MicStreamStop {
            survey_id: "srv_test".to_string(),
            stream_no,
            reason: Some("failed".to_string()),
        }),
    )
    .await;
    send(
        &mut remote,
        "c-1",
        MessageBody::SetVolume(SetVolume { volume: 37.0 }),
    )
    .await;
    receive_ack(&mut remote, "set_volume").await;
    mic.send(frame(stream_no, 480, 480, false)).await.unwrap();
    stream_events(&backend, 3).await;
    drop(remote);
    wait_for_live(&server, 1).await;
    assert_eq!(
        *backend.stream_events.lock().unwrap(),
        vec![
            format!("started:srv_test:{stream_no}"),
            format!("chunk:{stream_no}:0:0:480:false"),
            format!("chunk:{stream_no}:480:0:480:false"),
        ]
    );
    server.shutdown();
    let _ = std::fs::remove_dir_all(dir);
}

#[tokio::test]
async fn only_the_phone_that_joined_last_records() {
    let (server, backend, dir) = start_server("two-capture").await;
    let (mut remote, _) = joined_phone(&server, capabilities()).await;
    let (mut mic, _) = joined_phone(&server, capabilities()).await;
    // Each join brought a request of its own from the test backend.
    receive_type(&mut remote, "capture_request").await;
    receive_type(&mut mic, "capture_request").await;
    server.request_capture(capture_request("pt_001")).unwrap();
    receive_type(&mut mic, "capture_request").await;
    assert_no_type(&mut remote, "capture_request", QUIET).await;

    send(
        &mut remote,
        "r-1",
        MessageBody::CaptureReady(CaptureReady {
            survey_id: "srv_test".to_string(),
            point_id: "pt_001".to_string(),
            captured_at_ms: None,
        }),
    )
    .await;
    let error = next_error(&mut remote).await;
    assert_eq!(error.code, ErrorCode::CaptureRejected);
    assert_eq!(error.reply_to.as_deref(), Some("r-1"));
    let bytes = float_bytes(&[0.1; 16]);
    send(
        &mut remote,
        "u-1",
        MessageBody::CaptureUpload(CaptureUpload {
            survey_id: "srv_test".to_string(),
            point_id: "pt_001".to_string(),
            sequence: 0,
            sample_count: 16,
            pcm_base64: base64::engine::general_purpose::STANDARD.encode(&bytes),
            sha256: sha256_hex(&bytes),
            final_chunk: false,
            captured_at_ms: None,
        }),
    )
    .await;
    let error = next_error(&mut remote).await;
    assert_eq!(error.code, ErrorCode::CaptureRejected);
    assert_eq!(error.reply_to.as_deref(), Some("u-1"));
    assert!(backend.ready.lock().unwrap().is_empty(), "no sweep plays");

    // A cancel is for the phone that records.
    server.cancel_capture("srv_test", "pt_001");
    assert_eq!(next_error(&mut mic).await.code, ErrorCode::CaptureRejected);
    assert_no_type(&mut remote, "error", QUIET).await;
    server.shutdown();
    let _ = std::fs::remove_dir_all(dir);
}

#[tokio::test]
async fn the_other_phone_takes_over_when_the_microphone_leaves() {
    let (server, backend, dir) = start_server("two-leave").await;
    let (mut other, _) = joined_phone(&server, capabilities()).await;
    let (mut mic, _) = joined_phone(&server, capabilities()).await;
    server.request_capture(capture_request("pt_007")).unwrap();
    receive_type(&mut mic, "capture_request").await;
    drop(mic);
    wait_until("the desktop hears that the capture is lost", || {
        backend.left.lock().unwrap().len() == 1
    })
    .await;
    assert_eq!(server.joined_phones(), 1);

    let stream_no = server
        .request_mic_stream("srv_test", StreamPurpose::Locate, 480, 60)
        .expect("request");
    accept_stream(&mut other).await;
    assert_eq!(
        stream_events(&backend, 1).await,
        [format!("started:srv_test:{stream_no}")]
    );
    server.shutdown();
    let _ = std::fs::remove_dir_all(dir);
}
