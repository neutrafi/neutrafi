//! Remote views, actions and position updates.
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
use futures_util::StreamExt;
use nf_remote_proto::{ErrorCode, Message, MessageBody};
use nf_remote_server::ServerError;
use std::time::Duration;
use tokio_tungstenite::tungstenite::Message as WsMessage;

#[tokio::test]
async fn remote_views_reach_the_phone_and_actions_reach_the_backend() {
    use nf_remote_proto::{Capability, RemoteActionId, RemoteViewId};
    let (server, backend, _dir) = start_server("remote-actions").await;
    let (mut socket, session) = joined_phone(
        &server,
        vec![Capability::Control, Capability::RemoteActions],
    )
    .await;
    assert!(session.contains(&Capability::RemoteActions));

    server
        .publish_remote_view(remote_view(
            1,
            RemoteViewId::Measure,
            vec![RemoteActionId::Retry, RemoteActionId::Skip],
        ))
        .expect("view 1");
    match receive_type(&mut socket, "remote_view").await.body {
        MessageBody::RemoteView(view) => {
            assert_eq!(view.revision, 1);
            assert_eq!(view.view, RemoteViewId::Measure);
        }
        other => panic!("expected remote_view, got {other:?}"),
    }

    send(&mut socket, "c-30", remote_action(1, RemoteActionId::Skip)).await;
    receive_ack(&mut socket, "remote_action").await;
    assert_eq!(stream_events(&backend, 1).await[0], "action:srv_test:Skip:");

    send(&mut socket, "c-31", remote_action(1, RemoteActionId::Apply)).await;
    match receive_type(&mut socket, "error").await.body {
        MessageBody::Error(error) => assert_eq!(error.code, ErrorCode::NotAvailable),
        other => panic!("expected error, got {other:?}"),
    }

    server
        .publish_remote_view(remote_view(
            2,
            RemoteViewId::Results,
            vec![RemoteActionId::Apply],
        ))
        .expect("view 2");
    assert!(server
        .publish_remote_view(remote_view(2, RemoteViewId::Results, vec![]))
        .is_err());
    match receive_type(&mut socket, "remote_view").await.body {
        MessageBody::RemoteView(view) => assert_eq!(view.revision, 2),
        other => panic!("expected remote_view, got {other:?}"),
    }
    send(&mut socket, "c-32", remote_action(1, RemoteActionId::Skip)).await;
    match receive_type(&mut socket, "error").await.body {
        MessageBody::Error(error) => {
            assert_eq!(error.code, ErrorCode::StaleView);
            assert!(error.retryable);
        }
        other => panic!("expected error, got {other:?}"),
    }
    // A stale action redraws the phone from the current view.
    match receive_type(&mut socket, "remote_view").await.body {
        MessageBody::RemoteView(view) => assert_eq!(view.revision, 2),
        other => panic!("expected remote_view, got {other:?}"),
    }
    assert_eq!(backend.stream_events.lock().unwrap().len(), 1);
}

#[tokio::test]
async fn positions_reach_a_mic_stream_phone() {
    use nf_remote_proto::Capability;
    let (server, _backend, _dir) = start_server("position").await;
    let (mut socket, session) =
        joined_phone(&server, vec![Capability::Control, Capability::MicStream]).await;
    assert!(session.contains(&Capability::MicStream));

    server
        .publish_position(position("srv_test", 1.25))
        .expect("position");
    match receive_type(&mut socket, "position_update").await.body {
        MessageBody::PositionUpdate(update) => {
            assert_eq!(update.survey_id, "srv_test");
            assert_eq!(update.x_m, 1.25);
            assert_eq!(update.y_m, 1.5);
            assert_eq!(update.uncertainty_m, 0.2);
            assert_eq!(update.tracking, nf_remote_proto::Tracking::Ok);
            assert!(!update.still);
            assert_eq!(update.band, Some(nf_remote_proto::LocateBand::B));
        }
        other => panic!("expected position_update, got {other:?}"),
    }
}

#[tokio::test]
async fn a_position_burst_delivers_few_and_the_newest_wins() {
    use nf_remote_proto::Capability;
    let (server, _backend, _dir) = start_server("position-burst").await;
    let (mut socket, _session) =
        joined_phone(&server, vec![Capability::Control, Capability::MicStream]).await;

    let newest = 29.0_f64 * 0.1;
    for index in 0..30 {
        server
            .publish_position(position("srv_test", index as f64 * 0.1))
            .expect("position");
    }
    let deadline = tokio::time::Instant::now() + Duration::from_millis(300);
    let mut received = Vec::new();
    while let Ok(frame) = tokio::time::timeout_at(deadline, socket.next()).await {
        match frame {
            Some(Ok(WsMessage::Text(text))) => {
                let message = Message::parse_json(text.as_str()).expect("server message validates");
                if let MessageBody::PositionUpdate(update) = message.body {
                    received.push(update);
                }
            }
            Some(Ok(_)) => {}
            Some(Err(_)) | None => break,
        }
    }
    assert!(
        (1..=3).contains(&received.len()),
        "expected at most 2 to 3 position_update messages, got {received:?}"
    );
    assert_eq!(received.last().unwrap().x_m, newest);
}

#[tokio::test]
async fn positions_skip_phones_without_mic_stream_or_on_another_survey() {
    use nf_remote_proto::Capability;
    let (server, _backend, _dir) = start_server("position-skip").await;
    let (mut plain, _session) = joined_phone(&server, vec![Capability::Control]).await;
    server
        .publish_position(position("srv_test", 1.0))
        .expect("position");
    assert_no_type(&mut plain, "position_update", Duration::from_millis(400)).await;

    let (mut other, _session) =
        joined_phone(&server, vec![Capability::Control, Capability::MicStream]).await;
    server
        .publish_position(position("srv_other", 2.0))
        .expect("position");
    assert_no_type(&mut other, "position_update", Duration::from_millis(400)).await;
}

#[tokio::test]
async fn an_invalid_position_is_rejected() {
    let (server, _backend, _dir) = start_server("position-invalid").await;
    let mut nan = position("srv_test", 1.0);
    nan.x_m = f64::NAN;
    assert!(matches!(
        server.publish_position(nan),
        Err(ServerError::Position(_))
    ));
    assert!(matches!(
        server.publish_position(position("srv_test", -1.0)),
        Err(ServerError::Position(_))
    ));
    server.clear_position();
}
