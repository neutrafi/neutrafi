use super::*;

#[tokio::test]
pub(super) async fn a_paired_phone_rejoins_a_resumed_survey_without_a_new_code() {
    let dir = temp_dir("restart");
    let app_data = dir.join("app-data");
    let draft_id = "draft-restart";

    // First run: a linked survey, and the paired phone records one spot.
    let hub = hub_storing_phone_captures(&app_data);
    let server = start_desktop(&dir, hub.clone()).await;
    let pin = server.pin();
    let survey_id = hub
        .start_linked(
            Some("Restart room".to_string()),
            Some(3),
            survey_sweep(),
            Some(draft_id.to_string()),
            Some(pin.clone()),
        )
        .unwrap()
        .survey_id;
    let mut phone = connect(&server).await;
    let paired = pair_phone(&server, &mut phone).await;
    let token = paired.pairing_token.clone().expect("first pairing token");
    join(&mut phone, &survey_id).await;
    let (request, reply) = hub
        .request_capture(CaptureAsk {
            draft_id: draft_id.to_string(),
            ..ask("p0", CaptureChannel::Left)
        })
        .unwrap();
    server.request_capture(request).unwrap();
    record_next(&mut phone).await;
    assert!(reply.recv_timeout(Duration::from_secs(5)).unwrap().is_ok());
    drop(phone);
    stop(&server);
    drop(server);
    drop(hub);

    // Second run: the desktop starts from the same directories.
    let hub = hub_storing_phone_captures(&app_data);
    let server = start_desktop(&dir, hub.clone()).await;
    assert_eq!(server.pin(), pin, "the desktop identity survives a restart");

    // The paired phone reconnects and is told where to continue. Nothing is live yet.
    let mut phone = connect(&server).await;
    let auth_ok = reauthenticate(&mut phone, &token).await;
    let hint = auth_ok
        .resume
        .clone()
        .expect("auth_ok carries the resume hint");
    assert_eq!(hint.survey_id, survey_id);
    assert_eq!(hint.point_count, 3);
    assert!(
        hint.captured_point_ids.is_empty(),
        "the desktop, not the phone, knows which spots are measured"
    );
    assert!(
        !hint.active,
        "the survey is not loaded until the wizard resumes it"
    );

    // The draft keeps the phone recording under its spot and real channel.
    let restored = CaptureStore::with_root(&app_data)
        .restore_draft(draft_id)
        .unwrap();
    assert_eq!(restored.restored.len(), 1);
    assert_eq!(restored.restored[0].handle, "draft-restart/p0/left");
    assert_eq!(
        restored.restored[0].upload_sha256.as_deref().map(str::len),
        Some(64)
    );
    assert!(restored.restored[0].captured_at_ms.is_some());

    // The wizard re-arms the survey under its original id, loading the draft's
    // recordings as the desktop command does and mapping them to phone positions.
    let link = survey_link::find_for_draft(&app_data, draft_id).expect("saved link");
    let restored = neutrafi_desktop::survey_session::restore_linked_captures(
        &CaptureStore::with_root(&app_data),
        &link,
    )
    .unwrap();
    assert_eq!(restored.restored.len(), 1);
    assert_eq!(restored.restored[0].point_id, "pt_001");
    assert_eq!(restored.restored[0].handle, "draft-restart/p0/left");
    let resumed = hub.resume(link, &restored.restored, &pin).unwrap();
    assert_eq!(resumed.point_index, 2);
    assert!(
        resumed.points[0].captured,
        "the stored position is restored"
    );
    assert!(!resumed.points[1].captured);

    // The phone rejoins with its pairing token and waits for the desktop.
    join(&mut phone, &survey_id).await;
    let (request, reply) = hub
        .request_capture(CaptureAsk {
            draft_id: draft_id.to_string(),
            ..ask("p1", CaptureChannel::Right)
        })
        .unwrap();
    server.request_capture(request).unwrap();
    record_next(&mut phone).await;
    assert_eq!(
        reply
            .recv_timeout(Duration::from_secs(5))
            .unwrap()
            .unwrap()
            .summary
            .handle,
        "draft-restart/p1/right"
    );

    // A reconnect now reports the survey as live.
    drop(phone);
    let mut again = connect(&server).await;
    let live = reauthenticate(&mut again, &token)
        .await
        .resume
        .expect("hint");
    assert!(live.active);

    // A phone that never joined this survey is refused, with the reason.
    let mut stranger = connect(&server).await;
    let stranger_auth = pair_phone(&server, &mut stranger).await;
    assert!(
        stranger_auth.resume.is_none(),
        "no hint for an unpaired phone"
    );
    send(
        &mut stranger,
        "c-join",
        MessageBody::SurveyJoin(SurveyJoin {
            survey_id: Some(survey_id.clone()),
            role: SurveyRole::PhoneMic,
        }),
    )
    .await;
    match receive(&mut stranger).await.body {
        MessageBody::Error(error) => {
            assert_eq!(error.code, ErrorCode::PermissionDenied);
            assert!(!error.retryable);
            assert!(error.message.contains("not paired"), "{}", error.message);
        }
        other => panic!("expected permission_denied, got {other:?}"),
    }

    stop(&server);
    let _ = std::fs::remove_dir_all(dir);
}

#[tokio::test]
pub(super) async fn an_expired_link_is_not_offered_and_cannot_be_resumed() {
    let dir = temp_dir("expired");
    let app_data = dir.join("app-data");
    let draft_id = "draft-expired";

    let hub = hub_storing_phone_captures(&app_data);
    let server = start_desktop(&dir, hub.clone()).await;
    let pin = server.pin();
    let survey_id = hub
        .start_linked(
            Some("Old room".to_string()),
            Some(3),
            survey_sweep(),
            Some(draft_id.to_string()),
            Some(pin.clone()),
        )
        .unwrap()
        .survey_id;
    let mut phone = connect(&server).await;
    let token = pair_phone(&server, &mut phone)
        .await
        .pairing_token
        .expect("first pairing token");
    join(&mut phone, &survey_id).await;
    drop(phone);
    stop(&server);
    drop(server);
    drop(hub);

    // The link has not changed for thirty days and a little more.
    let path = survey_link::link_path(&app_data, &survey_id);
    let mut value: serde_json::Value =
        serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
    let stale = survey_link::now_ms() - survey_link::LINK_TTL_MS - 60_000;
    value["updatedAtMs"] = serde_json::json!(stale);
    std::fs::write(&path, serde_json::to_vec(&value).unwrap()).unwrap();

    let hub = hub_storing_phone_captures(&app_data);
    let server = start_desktop(&dir, hub.clone()).await;
    let mut phone = connect(&server).await;
    let auth_ok = reauthenticate(&mut phone, &token).await;
    assert!(auth_ok.resume.is_none(), "an expired link is not offered");

    let link = survey_link::find_for_draft(&app_data, draft_id).expect("the file is still there");
    assert_eq!(
        link.check_resumable(survey_link::now_ms(), &server.pin()),
        Err(LinkError::Expired)
    );
    let restored = CaptureStore::with_root(&app_data)
        .load_survey(&survey_id)
        .unwrap();
    match hub.resume(link, &restored.restored, &server.pin()) {
        Err(SurveyError::Link(LinkError::Expired)) => {}
        Err(other) => panic!("expected an expired link, got {other}"),
        Ok(_) => panic!("an expired link must not resume"),
    }

    // Nothing is live, so the phone's join is refused.
    send(
        &mut phone,
        "c-join",
        MessageBody::SurveyJoin(SurveyJoin {
            survey_id: Some(survey_id.clone()),
            role: SurveyRole::PhoneMic,
        }),
    )
    .await;
    match receive(&mut phone).await.body {
        MessageBody::Error(error) => assert_eq!(error.code, ErrorCode::SurveyNotActive),
        other => panic!("expected survey_not_active, got {other:?}"),
    }

    stop(&server);
    let _ = std::fs::remove_dir_all(dir);
}
