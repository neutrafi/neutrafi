use super::*;

#[tokio::test]
pub(super) async fn stopping_a_survey_tells_the_joined_phone_and_clears_its_join() {
    use nf_remote_proto::{SurveyEndReason, SurveyEnded};
    let (server, hub, dir) = start_server("stop").await;
    let started = hub
        .start_with_sweep(Some("Studio room".to_string()), Some(3), survey_sweep())
        .unwrap();
    let mut phone = connect(&server).await;
    pair_and_authenticate(&server, &mut phone).await;
    join(&mut phone, &started.survey_id).await;
    assert_eq!(server.joined_phones(), 1);

    // As `remote_survey_stop` does when the desktop finishes or discards the
    // survey: clear the view, end the survey on the server, then stop the hub.
    server.clear_remote_view();
    server.end_survey(&started.survey_id, SurveyEndReason::DesktopEnded);
    assert!(hub.stop(SurveyEndReason::DesktopEnded).unwrap().is_some());

    let ended = receive_type(&mut phone, "survey_ended").await;
    match ended.body {
        MessageBody::SurveyEnded(SurveyEnded { survey_id, reason }) => {
            assert_eq!(survey_id, started.survey_id);
            assert_eq!(reason, SurveyEndReason::DesktopEnded);
        }
        other => panic!("expected survey_ended, got {other:?}"),
    }
    let state = receive_type(&mut phone, "state").await;
    match state.body {
        MessageBody::State(state) => assert!(state.survey.is_none()),
        other => panic!("expected state, got {other:?}"),
    }
    for _ in 0..200 {
        if server.joined_phones() == 0 {
            break;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    assert_eq!(server.joined_phones(), 0);

    // The phone is back to idle and can join the next survey without waiting
    // for the old join count to clear.
    let next = hub
        .start_with_sweep(Some("Next room".to_string()), Some(3), survey_sweep())
        .unwrap();
    join(&mut phone, &next.survey_id).await;
    assert_eq!(server.joined_phones(), 1);
    stop(&server);
    let _ = std::fs::remove_dir_all(dir);
}
