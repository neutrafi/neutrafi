//! Phone remote actions and phone log uploads.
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
use nf_remote_proto::{ErrorCode, Message, MessageBody};
use std::time::Duration;
use tokio_tungstenite::tungstenite::Message as WsMessage;

#[tokio::test]
async fn every_phone_remote_action_parses_and_reaches_the_backend() {
    use nf_remote_proto::{Capability, RemoteAction, RemoteActionId, RemoteViewId};
    let (server, backend, _dir) = start_server("all-actions").await;
    let (mut socket, _session) = joined_phone(
        &server,
        vec![
            Capability::Control,
            Capability::SurveyMic,
            Capability::RemoteActions,
        ],
    )
    .await;
    let actions = vec![
        RemoteActionId::ConfirmSetup,
        RemoteActionId::ChooseArea,
        RemoteActionId::StartCapture,
        RemoteActionId::Retry,
        RemoteActionId::Skip,
        RemoteActionId::StopHere,
        RemoteActionId::Continue,
        RemoteActionId::RemoveSpot,
        RemoteActionId::PickTarget,
        RemoteActionId::FineTune,
        RemoteActionId::SetAddon,
        RemoteActionId::SetStrength,
        RemoteActionId::AbSelect,
        RemoteActionId::BlindAnswer,
        RemoteActionId::KeepPrevious,
        RemoteActionId::Apply,
    ];
    server
        .publish_remote_view(remote_view(1, RemoteViewId::Measure, actions.clone()))
        .expect("view");
    match receive_type(&mut socket, "remote_view").await.body {
        MessageBody::RemoteView(view) => assert_eq!(view.actions, actions),
        other => panic!("expected remote_view, got {other:?}"),
    }

    let cases: Vec<(RemoteActionId, Option<serde_json::Value>)> = vec![
        (RemoteActionId::ConfirmSetup, None),
        (
            RemoteActionId::ChooseArea,
            Some(serde_json::json!({ "area": "sofa" })),
        ),
        (RemoteActionId::StartCapture, None),
        (RemoteActionId::Retry, None),
        (RemoteActionId::Skip, None),
        (RemoteActionId::StopHere, None),
        (RemoteActionId::Continue, None),
        (
            RemoteActionId::RemoveSpot,
            Some(serde_json::json!({ "pointId": "pt_001" })),
        ),
        (
            RemoteActionId::PickTarget,
            Some(serde_json::json!({ "targetId": "saved:0" })),
        ),
        (
            RemoteActionId::FineTune,
            Some(serde_json::json!({ "bassDb": 1.5, "trebleDb": -0.5 })),
        ),
        (
            RemoteActionId::SetAddon,
            Some(serde_json::json!({ "addon": "night", "enabled": true })),
        ),
        (
            RemoteActionId::SetStrength,
            Some(serde_json::json!({ "strength": "normal" })),
        ),
        (
            RemoteActionId::AbSelect,
            Some(serde_json::json!({ "side": "b" })),
        ),
        (
            RemoteActionId::BlindAnswer,
            Some(serde_json::json!({ "trialId": "trial_1", "answer": "y" })),
        ),
        (RemoteActionId::KeepPrevious, None),
        (RemoteActionId::Apply, None),
    ];
    assert_eq!(cases.len(), actions.len());
    for (index, (action, value)) in cases.into_iter().enumerate() {
        let message = Message::new(
            format!("c-action-{index}"),
            MessageBody::RemoteAction(RemoteAction {
                survey_id: "srv_test".to_string(),
                revision: 1,
                action,
                value: value.clone(),
            }),
        );
        let text = message.to_json().expect("remote_action json");
        let parsed = Message::parse_json(&text).expect("Rust parser accepts the action");
        assert_eq!(parsed.body.type_name(), "remote_action");
        socket
            .send(WsMessage::Text(text.into()))
            .await
            .expect("send");
        receive_ack(&mut socket, "remote_action").await;
        let expected = format!(
            "action:srv_test:{action:?}:{}",
            value.map(|value| value.to_string()).unwrap_or_default()
        );
        let events = stream_events(&backend, index + 1).await;
        assert_eq!(
            events.last().map(String::as_str),
            Some(expected.as_str()),
            "action {action:?} reached the backend"
        );
    }
    assert_eq!(backend.stream_events.lock().unwrap().len(), 16);
}

#[tokio::test]
async fn a_double_tap_runs_an_action_once() {
    use nf_remote_proto::{Capability, RemoteActionId, RemoteViewId};
    let (server, backend, dir) = start_server("double-tap").await;
    let (mut socket, _) = joined_phone(
        &server,
        vec![Capability::SurveyMic, Capability::RemoteActions],
    )
    .await;
    let skip = |revision| remote_view(revision, RemoteViewId::Measure, vec![RemoteActionId::Skip]);
    server.publish_remote_view(skip(1)).expect("view 1");
    receive_type(&mut socket, "remote_view").await;

    send(&mut socket, "t-1", remote_action(1, RemoteActionId::Skip)).await;
    send(&mut socket, "t-2", remote_action(1, RemoteActionId::Skip)).await;
    receive_ack(&mut socket, "remote_action").await;
    let error = next_error(&mut socket).await;
    assert_eq!(error.code, ErrorCode::StaleView);
    assert_eq!(error.reply_to.as_deref(), Some("t-2"));
    assert!(error.retryable);
    assert_eq!(backend.stream_events.lock().unwrap().len(), 1);

    // The step that follows takes an action at once.
    server.publish_remote_view(skip(2)).expect("view 2");
    send(&mut socket, "t-3", remote_action(2, RemoteActionId::Skip)).await;
    receive_ack(&mut socket, "remote_action").await;
    assert_eq!(backend.stream_events.lock().unwrap().len(), 2);

    // An action that changed nothing brings no new view, so the phone must be
    // able to go on from this one.
    tokio::time::sleep(Duration::from_millis(1_100)).await;
    send(&mut socket, "t-4", remote_action(2, RemoteActionId::Skip)).await;
    receive_ack(&mut socket, "remote_action").await;
    assert_eq!(backend.stream_events.lock().unwrap().len(), 3);
    server.shutdown();
    let _ = std::fs::remove_dir_all(dir);
}

#[tokio::test]
async fn a_phone_without_remote_actions_sees_no_views() {
    use nf_remote_proto::{Capability, RemoteActionId, RemoteViewId};
    let (server, backend, _dir) = start_server("remote-none").await;
    let (mut socket, session) = joined_phone(&server, vec![Capability::Control]).await;
    assert!(!session.contains(&Capability::RemoteActions));
    server
        .publish_remote_view(remote_view(
            1,
            RemoteViewId::Measure,
            vec![RemoteActionId::Skip],
        ))
        .expect("view");
    tokio::time::sleep(Duration::from_millis(600)).await;
    send(&mut socket, "c-40", remote_action(1, RemoteActionId::Skip)).await;
    for _ in 0..12 {
        let message = receive(&mut socket).await;
        assert_ne!(message.body.type_name(), "remote_view");
        if let MessageBody::Error(error) = message.body {
            assert_eq!(error.code, ErrorCode::NotAvailable);
            assert!(backend.stream_events.lock().unwrap().is_empty());
            return;
        }
    }
    panic!("never received the not_available error");
}

#[tokio::test]
async fn phone_log_reaches_the_backend_only_from_a_paired_phone() {
    use nf_remote_proto::Capability;
    let (server, backend, _dir) = start_server("phone-log").await;
    let ticket = server.start_pairing().expect("pairing armed");
    let (mut phone, _, _, _) = pair_phone(
        &server,
        &ticket,
        "Log Phone",
        vec![Capability::Control, Capability::PhoneLog],
    )
    .await;
    let text = "2026-12-19T10:00:00.000Z info pair.started\n".to_string();
    let length = text.len();
    send(
        &mut phone,
        "l-1",
        MessageBody::PhoneLog(nf_remote_proto::PhoneLog { text }),
    )
    .await;
    let ack = receive_ack(&mut phone, "phone_log").await;
    assert!(matches!(ack.body, MessageBody::Ack(_)));
    assert!(backend.calls().contains(&format!("phone_log:{length}")));
}

#[tokio::test]
async fn phone_log_is_refused_before_pairing_and_when_oversize() {
    let (server, backend, _dir) = start_server("phone-log-refuse").await;
    let mut anonymous = connect(&server, &server.pin()).await.expect("connect");
    send(
        &mut anonymous,
        "l-2",
        MessageBody::PhoneLog(nf_remote_proto::PhoneLog {
            text: "info pair.started".to_string(),
        }),
    )
    .await;
    match receive(&mut anonymous).await.body {
        MessageBody::Error(error) => {
            assert_eq!(error.code, ErrorCode::NotAuthenticated);
            assert_eq!(error.reply_to.as_deref(), Some("l-2"));
        }
        other => panic!("expected error, got {other:?}"),
    }

    let ticket = server.start_pairing().expect("pairing armed");
    let (mut phone, _, _, _) = pair_phone(
        &server,
        &ticket,
        "Big Log Phone",
        vec![nf_remote_proto::Capability::PhoneLog],
    )
    .await;
    // Valid frame size, but over the phone_log text limit: refused by validation.
    let oversize = format!(
        r#"{{"protocol":"neutrafi.remote","version":1,"id":"l-3","type":"phone_log","payload":{{"text":"{}"}}}}"#,
        "x".repeat(nf_remote_proto::MAX_PHONE_LOG_TEXT_BYTES + 1)
    );
    phone
        .send(WsMessage::Text(oversize.into()))
        .await
        .expect("send");
    match receive(&mut phone).await.body {
        MessageBody::Error(error) => assert_eq!(error.code, ErrorCode::InvalidArgument),
        other => panic!("expected error, got {other:?}"),
    }
    assert!(!backend
        .calls()
        .iter()
        .any(|call| call.starts_with("phone_log:")));
}
