//! Ending a survey from the desktop reaches every joined phone and clears
//! joined state, view and advertisement.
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
use nf_remote_proto::{MessageBody, RemoteActionId, RemoteViewId, SurveyEndReason};
use std::time::Duration;

#[tokio::test]
async fn ending_a_survey_tells_every_joined_phone_and_clears_its_state() {
    let (server, backend, dir) = start_server("end-survey").await;
    let (mut first, _) = joined_phone(&server, vec![nf_remote_proto::Capability::SurveyMic]).await;
    let (mut second, _) = joined_phone(&server, vec![nf_remote_proto::Capability::SurveyMic]).await;
    server
        .publish_remote_view(remote_view(
            1,
            RemoteViewId::Measure,
            vec![RemoteActionId::Skip],
        ))
        .expect("view");
    assert_eq!(server.joined_phones(), 2);

    server.end_survey("srv_test", SurveyEndReason::DesktopEnded);

    for socket in [&mut first, &mut second] {
        let ended = receive_type(socket, "survey_ended").await;
        match ended.body {
            MessageBody::SurveyEnded(ended) => {
                assert_eq!(ended.survey_id, "srv_test");
                assert_eq!(ended.reason, SurveyEndReason::DesktopEnded);
            }
            other => panic!("expected survey_ended, got {other:?}"),
        }
        let state = receive_type(socket, "state").await;
        match state.body {
            MessageBody::State(state) => assert!(state.survey.is_none()),
            other => panic!("expected state, got {other:?}"),
        }
    }
    for _ in 0..200 {
        if server.joined_phones() == 0 {
            break;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    assert_eq!(server.joined_phones(), 0);
    assert_eq!(backend.left.lock().unwrap().len(), 1);
    // The view and position were cleared: a new survey can start at revision 1.
    server
        .publish_remote_view(remote_view(
            1,
            RemoteViewId::Area,
            vec![RemoteActionId::ChooseArea],
        ))
        .expect("view cleared with the survey");
    assert_no_type(&mut first, "capture_request", Duration::from_millis(50)).await;
    server.shutdown();
    let _ = std::fs::remove_dir_all(dir);
}

#[tokio::test]
async fn ending_a_survey_leaves_a_connected_but_unjoined_phone_alone() {
    let (server, _backend, dir) = start_server("end-unjoined").await;
    let (mut joined, _) = joined_phone(&server, vec![nf_remote_proto::Capability::SurveyMic]).await;
    let ticket = server.start_pairing().expect("pairing armed");
    let (mut other, _, _, _) = pair_phone(
        &server,
        &ticket,
        "Bystander",
        vec![nf_remote_proto::Capability::SurveyMic],
    )
    .await;
    server.end_survey("srv_test", SurveyEndReason::Cancelled);
    let ended = receive_type(&mut joined, "survey_ended").await;
    assert!(matches!(ended.body, MessageBody::SurveyEnded(_)));
    assert_no_type(&mut other, "survey_ended", Duration::from_millis(150)).await;
    server.shutdown();
    let _ = std::fs::remove_dir_all(dir);
}
