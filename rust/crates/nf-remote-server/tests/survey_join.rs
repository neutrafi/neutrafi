//! Survey join, join rate limit and capture-ready checks.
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
use nf_remote_proto::{Capability, CaptureReady, ErrorCode, MessageBody, SurveyJoin, SurveyRole};

fn join(survey_id: Option<&str>) -> MessageBody {
    MessageBody::SurveyJoin(SurveyJoin {
        survey_id: survey_id.map(str::to_string),
        role: SurveyRole::PhoneMic,
    })
}

fn ready(survey_id: &str, point_id: &str) -> MessageBody {
    MessageBody::CaptureReady(CaptureReady {
        survey_id: survey_id.to_string(),
        point_id: point_id.to_string(),
        captured_at_ms: None,
    })
}

#[tokio::test]
async fn join_before_pairing_is_refused_and_joins_nothing() {
    let (server, _backend, dir) = start_server("join-unpaired").await;
    let mut socket = connect(&server, &server.pin()).await.unwrap();
    send(&mut socket, "h-1", MessageBody::Hello(test_hello())).await;
    receive(&mut socket).await;
    send(&mut socket, "j-1", join(None)).await;
    let error = next_error(&mut socket).await;
    assert_eq!(error.code, ErrorCode::NotAuthenticated);
    assert_eq!(error.reply_to.as_deref(), Some("j-1"));
    assert_eq!(server.joined_phones(), 0);
    server.shutdown();
    let _ = std::fs::remove_dir_all(dir);
}

#[tokio::test]
async fn fourth_join_within_a_minute_is_rate_limited_and_rejoin_counts_once() {
    let (server, _backend, dir) = start_server("join-rate").await;
    let ticket = server.start_pairing().expect("pairing armed");
    let (mut socket, _, _, _) =
        pair_phone(&server, &ticket, "Joiner", vec![Capability::SurveyMic]).await;

    for attempt in 0..3 {
        send(&mut socket, &format!("j-{attempt}"), join(None)).await;
        receive_ack(&mut socket, "survey_join").await;
        assert_eq!(server.joined_phones(), 1, "rejoining counts one phone");
    }
    send(&mut socket, "j-3", join(None)).await;
    let error = next_error(&mut socket).await;
    assert_eq!(error.code, ErrorCode::RateLimited);
    assert!(error.retryable);
    assert_eq!(error.reply_to.as_deref(), Some("j-3"));
    let retry = error.details.expect("retryAfterMs")["retryAfterMs"]
        .as_u64()
        .expect("number");
    assert!(retry > 0 && retry <= 60_000, "retry {retry}");
    assert_eq!(server.joined_phones(), 1);
    server.shutdown();
    let _ = std::fs::remove_dir_all(dir);
}

#[tokio::test]
async fn capture_ready_before_joining_is_not_active() {
    let (server, backend, dir) = start_server("ready-unjoined").await;
    let ticket = server.start_pairing().expect("pairing armed");
    let (mut socket, _, _, _) =
        pair_phone(&server, &ticket, "Idle", vec![Capability::SurveyMic]).await;
    send(&mut socket, "r-1", ready("srv_test", "pt_001")).await;
    let error = next_error(&mut socket).await;
    assert_eq!(error.code, ErrorCode::SurveyNotActive);
    assert!(error.retryable);
    assert_eq!(error.reply_to.as_deref(), Some("r-1"));
    assert!(backend.ready.lock().unwrap().is_empty());
    server.shutdown();
    let _ = std::fs::remove_dir_all(dir);
}

#[tokio::test]
async fn capture_ready_names_the_wrong_survey_and_the_wrong_point() {
    let (server, backend, dir) = start_server("ready-wrong").await;
    let (mut socket, _) = joined_phone(&server, vec![Capability::SurveyMic]).await;

    send(&mut socket, "r-1", ready("srv_other", "pt_001")).await;
    let error = next_error(&mut socket).await;
    assert_eq!(error.code, ErrorCode::InvalidArgument);
    assert_eq!(error.reply_to.as_deref(), Some("r-1"));
    assert_eq!(error.details.expect("details")["surveyId"], "srv_other");

    send(&mut socket, "r-2", ready("srv_test", "pt_999")).await;
    let error = next_error(&mut socket).await;
    assert_eq!(error.code, ErrorCode::CaptureRejected);
    assert_eq!(error.reply_to.as_deref(), Some("r-2"));
    assert!(backend.ready.lock().unwrap().is_empty());

    send(&mut socket, "r-3", ready("srv_test", "pt_001")).await;
    receive_ack(&mut socket, "capture_ready").await;
    assert_eq!(
        backend.ready.lock().unwrap().clone(),
        vec![("srv_test".to_string(), "pt_001".to_string())]
    );
    server.shutdown();
    let _ = std::fs::remove_dir_all(dir);
}

#[tokio::test]
async fn capture_ready_with_default_backend_reports_not_available() {
    let (server, dir) = start_with("ready-default", std::sync::Arc::new(Joining), |_| {}).await;
    let ticket = server.start_pairing().expect("pairing armed");
    let (mut socket, _, _, _) =
        pair_phone(&server, &ticket, "Phone", vec![Capability::SurveyMic]).await;
    send(&mut socket, "j-1", join(Some("srv_test"))).await;
    receive_ack(&mut socket, "survey_join").await;
    send(&mut socket, "r-1", ready("srv_test", "pt_001")).await;
    let error = next_error(&mut socket).await;
    assert_eq!(error.code, ErrorCode::NotAvailable);
    assert_eq!(error.message, "This desktop cannot play a survey sweep.");
    server.shutdown();
    let _ = std::fs::remove_dir_all(dir);
}
