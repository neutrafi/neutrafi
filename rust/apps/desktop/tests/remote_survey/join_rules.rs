use super::*;

#[tokio::test]
pub(super) async fn survey_join_is_survey_not_active_without_an_active_survey() {
    let (server, _hub, dir) = start_server("not-active").await;
    let mut socket = connect(&server).await;
    pair_and_authenticate(&server, &mut socket).await;

    send(
        &mut socket,
        "c-join",
        MessageBody::SurveyJoin(SurveyJoin {
            survey_id: None,
            role: SurveyRole::PhoneMic,
        }),
    )
    .await;
    let error = receive(&mut socket).await;
    match error.body {
        MessageBody::Error(error) => {
            assert_eq!(error.code, ErrorCode::SurveyNotActive);
            assert!(error.retryable);
        }
        other => panic!("expected survey_not_active, got {other:?}"),
    }

    // Control commands still work after a refused survey join.
    send(
        &mut socket,
        "c-volume",
        MessageBody::SetVolume(SetVolume { volume: 61.0 }),
    )
    .await;
    assert!(matches!(
        receive(&mut socket).await.body,
        MessageBody::Ack(_)
    ));
    assert!(matches!(
        receive(&mut socket).await.body,
        MessageBody::State(_)
    ));

    server.shutdown();
    let _ = std::fs::remove_dir_all(dir);
}

#[tokio::test]
pub(super) async fn capture_upload_before_join_is_survey_not_active() {
    let (server, _hub, dir) = start_server("capture-before-join").await;
    let mut socket = connect(&server).await;
    pair_and_authenticate(&server, &mut socket).await;

    let bytes = float_bytes(&[0.0, 0.1, -0.1, 0.0]);
    send(
        &mut socket,
        "c-up",
        MessageBody::CaptureUpload(CaptureUpload {
            survey_id: "srv_none".to_string(),
            point_id: "pt_001".to_string(),
            sequence: 0,
            sample_count: 4,
            pcm_base64: base64::engine::general_purpose::STANDARD.encode(&bytes),
            sha256: sha256_hex(&bytes),
            final_chunk: true,
            captured_at_ms: None,
        }),
    )
    .await;
    let error = receive(&mut socket).await;
    match error.body {
        MessageBody::Error(error) => assert_eq!(error.code, ErrorCode::SurveyNotActive),
        other => panic!("expected survey_not_active, got {other:?}"),
    }
    server.shutdown();
    let _ = std::fs::remove_dir_all(dir);
}

#[tokio::test]
pub(super) async fn a_mismatched_survey_id_is_refused() {
    let (server, hub, dir) = start_server("wrong-survey").await;
    hub.start_with_sweep(Some("Room".to_string()), Some(3), survey_sweep())
        .unwrap();
    let mut socket = connect(&server).await;
    pair_and_authenticate(&server, &mut socket).await;
    send(
        &mut socket,
        "c-join",
        MessageBody::SurveyJoin(SurveyJoin {
            survey_id: Some("srv_other".to_string()),
            role: SurveyRole::PhoneMic,
        }),
    )
    .await;
    let error = receive(&mut socket).await;
    match error.body {
        MessageBody::Error(error) => assert_eq!(error.code, ErrorCode::SurveyNotActive),
        other => panic!("expected survey_not_active, got {other:?}"),
    }
    server.shutdown();
    let _ = std::fs::remove_dir_all(dir);
}
