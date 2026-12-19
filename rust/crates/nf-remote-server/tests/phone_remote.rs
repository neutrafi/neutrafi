//! Remote views and actions, live positions, and the desktop API's refusals.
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
use nf_remote_proto::{
    Capability, CaptureRequest, ErrorCode, MessageBody, MicStreamRequest, RemoteActionId,
    RemoteViewId, SampleEncoding, StreamPurpose,
};
use std::time::Duration;

fn capabilities() -> Vec<Capability> {
    vec![
        Capability::Control,
        Capability::SurveyMic,
        Capability::RemoteActions,
        Capability::MicStream,
    ]
}

fn capture_request(survey_id: &str) -> CaptureRequest {
    CaptureRequest {
        survey_id: survey_id.to_string(),
        point_id: "pt_001".to_string(),
        duration_ms: 1000,
        sample_rate_hz: nf_remote_proto::CAPTURE_SAMPLE_RATE_HZ,
        channels: 1,
        encoding: SampleEncoding::F32le,
        max_chunk_bytes: 65_536,
        output_route: None,
    }
}

#[tokio::test]
async fn actions_are_checked_against_the_shown_revision_and_view() {
    let (server, backend, dir) = start_server("remote-checks").await;
    let (mut socket, _) = joined_phone(&server, capabilities()).await;

    // Nothing shown yet.
    send(
        &mut socket,
        "a-0",
        remote_action(1, RemoteActionId::StartCapture),
    )
    .await;
    let error = next_error(&mut socket).await;
    assert_eq!(error.code, ErrorCode::NotAvailable);
    assert_eq!(error.message, "The desktop is not showing a survey step.");

    server
        .publish_remote_view(remote_view(
            2,
            RemoteViewId::Measure,
            vec![RemoteActionId::StartCapture],
        ))
        .expect("view");
    let shown = receive_type(&mut socket, "remote_view").await;
    assert!(matches!(shown.body, MessageBody::RemoteView(_)));

    // Revision 3 has not been sent.
    send(
        &mut socket,
        "a-1",
        remote_action(3, RemoteActionId::StartCapture),
    )
    .await;
    let error = next_error(&mut socket).await;
    assert_eq!(error.code, ErrorCode::InvalidArgument);
    assert_eq!(error.message, "That revision has not been sent.");
    assert!(!error.retryable);

    // Revision 1 is stale: refused, and the phone is sent the current view again.
    send(
        &mut socket,
        "a-2",
        remote_action(1, RemoteActionId::StartCapture),
    )
    .await;
    let error = next_error(&mut socket).await;
    assert_eq!(error.code, ErrorCode::StaleView);
    assert!(error.retryable);
    let redraw = receive_type(&mut socket, "remote_view").await;
    assert!(matches!(redraw.body, MessageBody::RemoteView(_)));

    // An action the view does not offer.
    send(&mut socket, "a-3", remote_action(2, RemoteActionId::Skip)).await;
    let error = next_error(&mut socket).await;
    assert_eq!(error.code, ErrorCode::NotAvailable);
    assert_eq!(error.message, "That action is not available on this step.");

    // The offered action on the current revision reaches the backend.
    send(
        &mut socket,
        "a-4",
        remote_action(2, RemoteActionId::StartCapture),
    )
    .await;
    receive_ack(&mut socket, "remote_action").await;
    assert!(backend
        .stream_events
        .lock()
        .unwrap()
        .iter()
        .any(|event| event.starts_with("action:srv_test:StartCapture")));

    // Clearing the view leaves the phone with nothing to act on.
    server.clear_remote_view();
    send(
        &mut socket,
        "a-5",
        remote_action(2, RemoteActionId::StartCapture),
    )
    .await;
    let error = next_error(&mut socket).await;
    assert_eq!(error.message, "The desktop is not showing a survey step.");
    server.shutdown();
    let _ = std::fs::remove_dir_all(dir);
}

#[tokio::test]
async fn a_phone_without_remote_actions_cannot_act_even_when_joined() {
    let (server, _backend, dir) = start_server("remote-capability").await;
    let (mut socket, _) =
        joined_phone(&server, vec![Capability::Control, Capability::SurveyMic]).await;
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
        "Remote actions need a joined survey and the remote_actions capability."
    );
    server.shutdown();
    let _ = std::fs::remove_dir_all(dir);
}

#[tokio::test]
async fn a_view_for_another_survey_is_not_sent_to_the_phone() {
    let (server, _backend, dir) = start_server("remote-scope").await;
    let (mut socket, _) = joined_phone(&server, capabilities()).await;
    let mut other = remote_view(1, RemoteViewId::Levels, vec![RemoteActionId::Retry]);
    other.survey_id = "srv_other".to_string();
    server.publish_remote_view(other).expect("view");
    assert_no_type(&mut socket, "remote_view", Duration::from_millis(50)).await;
    server.shutdown();
    let _ = std::fs::remove_dir_all(dir);
}

#[tokio::test]
async fn view_is_sent_before_a_capture_request_that_follows_it() {
    let (server, _backend, dir) = start_server("remote-order").await;
    let (mut socket, _) = joined_phone(&server, capabilities()).await;
    server
        .publish_remote_view(remote_view(
            1,
            RemoteViewId::Measure,
            vec![RemoteActionId::StartCapture],
        ))
        .expect("view");
    let mut request = capture_request("srv_test");
    request.point_id = "pt_009".to_string();
    server.request_capture(request).expect("capture");
    // The join already queued its own capture_request for pt_001; wait for pt_009.
    let mut seen_view = false;
    loop {
        match receive(&mut socket).await.body {
            MessageBody::RemoteView(_) => seen_view = true,
            MessageBody::CaptureRequest(request) if request.point_id == "pt_009" => break,
            _ => {}
        }
    }
    assert!(
        seen_view,
        "the shown view arrives before the capture request"
    );
    server.shutdown();
    let _ = std::fs::remove_dir_all(dir);
}

#[tokio::test]
async fn live_positions_skip_unauthenticated_and_unjoined_phones() {
    let (server, _backend, dir) = start_server("positions-skip").await;

    // A connection that never authenticated.
    let mut raw = connect(&server, &server.pin()).await.unwrap();
    send(&mut raw, "h-1", MessageBody::Hello(test_hello())).await;
    receive(&mut raw).await;

    // A paired phone that has not joined the survey.
    let ticket = server.start_pairing().expect("pairing armed");
    let (mut unjoined, _, _, _) = pair_phone(&server, &ticket, "Unjoined", capabilities()).await;

    server
        .publish_position(position("srv_test", 1.0))
        .expect("position");
    assert_no_type(&mut raw, "position_update", Duration::from_millis(60)).await;
    assert_no_type(&mut unjoined, "position_update", Duration::from_millis(60)).await;
    server.shutdown();
    let _ = std::fs::remove_dir_all(dir);
}

#[tokio::test]
async fn desktop_api_refuses_requests_it_cannot_send() {
    let (server, _backend, dir) = start_server("api-refusals").await;

    // Without a joined phone, nothing can be asked of one.
    let error = server
        .request_mic_stream("srv_test", StreamPurpose::Locate, 480, 60)
        .expect_err("no phone joined");
    assert!(error.to_string().contains("no phone has joined a survey"));
    let error = server
        .request_capture(capture_request("srv_test"))
        .expect_err("no phone joined");
    assert!(error.to_string().contains("no phone has joined the survey"));

    let (mut socket, _) = joined_phone(&server, capabilities()).await;
    // A mic request with zero seconds fails protocol validation.
    let error = server
        .request_mic_stream("srv_test", StreamPurpose::Locate, 480, 0)
        .expect_err("zero seconds is invalid");
    assert!(error.to_string().starts_with("mic stream:"));
    // A capture with no survey id fails validation before any phone is asked.
    let error = server
        .request_capture(capture_request(""))
        .expect_err("empty survey id is invalid");
    assert!(error.to_string().starts_with("capture:"));

    let mut view = remote_view(1, RemoteViewId::Done, vec![]);
    view.survey_id = String::new();
    let error = server
        .publish_remote_view(view)
        .expect_err("empty survey id");
    assert!(error.to_string().starts_with("remote view:"));

    // A valid stream request with the largest frame the protocol allows is still sent.
    let stream_no = server
        .request_mic_stream("srv_test", StreamPurpose::Locate, 4_800, 900)
        .expect("valid request");
    let request = receive_type(&mut socket, "mic_stream_request").await;
    match request.body {
        MessageBody::MicStreamRequest(MicStreamRequest {
            stream_no: sent,
            frame_samples,
            ..
        }) => {
            assert_eq!(sent, stream_no);
            assert_eq!(frame_samples, 4_800);
        }
        other => panic!("expected mic_stream_request, got {other:?}"),
    }
    server.shutdown();
    let _ = std::fs::remove_dir_all(dir);
}

#[tokio::test]
async fn stopping_and_clearing_are_quiet_when_nothing_is_open() {
    let (server, backend, dir) = start_server("api-quiet").await;
    let (mut socket, _) = joined_phone(&server, capabilities()).await;
    server.clear_position();
    server.clear_remote_view();
    server.stop_mic_stream("srv_test", 9);
    assert_no_type(&mut socket, "mic_stream_stop", Duration::from_millis(40)).await;
    assert!(backend.stream_events.lock().unwrap().is_empty());
    server.shutdown();
    let _ = std::fs::remove_dir_all(dir);
}
