use super::*;

#[tokio::test]
pub(super) async fn the_desktop_asks_for_each_capture_and_the_upload_resolves_it() {
    let (server, hub, dir) = start_server("round-trip").await;
    let events = Arc::new(Mutex::new(Vec::<SurveyEvent>::new()));
    hub.set_event_sink({
        let events = events.clone();
        Arc::new(move |event| events.lock().unwrap().push(event))
    });
    let survey_id = hub
        .start_linked(
            Some("Integration room".to_string()),
            Some(3),
            survey_sweep(),
            Some(DRAFT.to_string()),
            None,
        )
        .unwrap()
        .survey_id;

    // A phone with no `remote_actions` (an older app) still joins and records.
    let mut socket = connect(&server).await;
    pair_and_authenticate(&server, &mut socket).await;
    assert_eq!(join(&mut socket, &survey_id).await, 1);
    assert_eq!(server.joined_phones(), 1);

    // The desktop asks for exactly one capture.
    let (request, reply) = desktop_request(&hub, &server, "p0", CaptureChannel::Left);
    let pushed = requested(&mut socket).await;
    assert_eq!(pushed, request);
    assert_eq!(pushed.sample_rate_hz, 48_000);
    assert_eq!(pushed.duration_ms, 6_020);
    assert_eq!(pushed.max_chunk_bytes, 65_536);
    assert_eq!(pushed.output_route, Some(vec![0]));
    assert!(matches!(
        hub.request_capture(ask("p1", CaptureChannel::Left)),
        Err(SurveyError::CaptureBusy)
    ));

    record_requested(&mut socket, &pushed).await;
    let done = reply
        .recv_timeout(Duration::from_secs(5))
        .unwrap()
        .expect("stored capture");
    assert_eq!(done.summary.handle, "draft-room/p0/left");
    assert_eq!(done.summary.channel, CaptureChannel::Left);
    assert_eq!(
        done.summary.upload_sha256.as_deref(),
        Some(sha256_hex(&float_bytes(&recording_for(&survey_sweep()))).as_str())
    );
    assert!(done.summary.snr_db.is_some());
    assert!(!done.clipped);
    assert!(!done.too_quiet);
    assert!(done.band_snr.is_some());
    // Nothing follows on its own.
    assert_no_capture_request(&mut socket, Duration::from_millis(300)).await;

    // The same spot again replaces its recording; a spot added later works too.
    let (again, reply) = desktop_request(&hub, &server, "p0", CaptureChannel::Left);
    assert_ne!(
        again.point_id, request.point_id,
        "every request has its own id"
    );
    record_next(&mut socket).await;
    assert_eq!(
        reply
            .recv_timeout(Duration::from_secs(5))
            .unwrap()
            .unwrap()
            .summary
            .handle,
        "draft-room/p0/left"
    );
    let (_, reply) = desktop_request(&hub, &server, "p14", CaptureChannel::Right);
    let right = requested(&mut socket).await;
    assert_eq!(right.output_route, Some(vec![1]));
    record_requested(&mut socket, &right).await;
    assert_eq!(
        reply
            .recv_timeout(Duration::from_secs(5))
            .unwrap()
            .unwrap()
            .summary
            .handle,
        "draft-room/p14/right"
    );

    let stored = CaptureStore::with_root(dir.join("app-data"))
        .load_survey(DRAFT)
        .unwrap();
    let mut handles: Vec<String> = stored.restored.iter().map(|c| c.handle.clone()).collect();
    handles.sort();
    assert_eq!(handles, ["draft-room/p0/left", "draft-room/p14/right"]);
    assert!(
        !hub.snapshot().unwrap().completed,
        "only the desktop ends the survey"
    );
    {
        let events = events.lock().unwrap();
        assert!(events
            .iter()
            .any(|event| matches!(event, SurveyEvent::PhoneJoined { .. })));
        assert_eq!(
            events
                .iter()
                .filter(|event| matches!(event, SurveyEvent::CaptureReceived { .. }))
                .count(),
            3
        );
        assert_eq!(
            events
                .iter()
                .filter(|event| matches!(event, SurveyEvent::SweepStarted { .. }))
                .count(),
            3
        );
    }
    server.shutdown();
    let _ = std::fs::remove_dir_all(dir);
}

#[tokio::test]
pub(super) async fn a_phone_that_leaves_fails_the_waiting_capture() {
    let (server, hub, dir) = start_server("leave").await;
    let survey_id = hub
        .start_with_sweep(Some("Leave room".to_string()), Some(3), survey_sweep())
        .unwrap()
        .survey_id;
    assert!(
        server
            .request_capture(
                hub.request_capture(ask("p0", CaptureChannel::Both))
                    .unwrap()
                    .0
            )
            .is_err(),
        "no phone has joined yet"
    );
    hub.cancel_capture(SurveyError::PhoneLeft);

    let mut socket = connect(&server).await;
    pair_and_authenticate(&server, &mut socket).await;
    join(&mut socket, &survey_id).await;
    let (_, reply) = desktop_request(&hub, &server, "p0", CaptureChannel::Both);
    let _ = requested(&mut socket).await;
    drop(socket);
    let outcome = tokio::task::spawn_blocking(move || reply.recv_timeout(Duration::from_secs(5)))
        .await
        .unwrap()
        .expect("an answer, not a hang");
    assert!(
        matches!(outcome, Err(SurveyError::PhoneLeft)),
        "{outcome:?}"
    );
    // The phone can come back and measure the spot again.
    let mut socket = connect(&server).await;
    pair_and_authenticate(&server, &mut socket).await;
    join(&mut socket, &survey_id).await;
    let (_, reply) = desktop_request(&hub, &server, "p0", CaptureChannel::Both);
    record_next(&mut socket).await;
    assert!(reply.recv_timeout(Duration::from_secs(5)).unwrap().is_ok());
    server.shutdown();
    let _ = std::fs::remove_dir_all(dir);
}

#[tokio::test]
pub(super) async fn a_capture_that_never_arrives_times_out_and_the_phone_is_told() {
    let (server, hub, dir) = start_server("timeout").await;
    let survey_id = hub
        .start_with_sweep(Some("Quiet room".to_string()), Some(3), survey_sweep())
        .unwrap()
        .survey_id;
    let mut socket = connect(&server).await;
    pair_and_authenticate(&server, &mut socket).await;
    join(&mut socket, &survey_id).await;
    let (request, reply) = desktop_request(&hub, &server, "p2", CaptureChannel::Right);
    let pushed = requested(&mut socket).await;

    // `remote_survey_capture` gives up the same way after its timeout.
    assert!(reply.recv_timeout(Duration::from_millis(200)).is_err());
    let cancelled = hub.cancel_capture(SurveyError::CaptureTimeout);
    assert_eq!(
        cancelled,
        Some((survey_id.clone(), request.point_id.clone()))
    );
    server.cancel_capture(&survey_id, &request.point_id);
    assert!(matches!(
        reply.recv().unwrap(),
        Err(SurveyError::CaptureTimeout)
    ));
    match receive_type(&mut socket, "error").await.body {
        MessageBody::Error(error) => {
            assert_eq!(error.code, ErrorCode::CaptureRejected);
            assert_eq!(
                error.details.as_ref().and_then(|d| d["pointId"].as_str()),
                Some(request.point_id.as_str())
            );
        }
        other => panic!("expected capture_rejected, got {other:?}"),
    }
    // A late upload for the abandoned request is refused.
    upload_recording(
        &mut socket,
        &survey_id,
        &pushed.point_id,
        &recording_for(&survey_sweep()),
    )
    .await;
    match receive_type(&mut socket, "error").await.body {
        MessageBody::Error(error) => assert_eq!(error.code, ErrorCode::CaptureRejected),
        other => panic!("expected capture_rejected, got {other:?}"),
    }
    server.shutdown();
    let _ = std::fs::remove_dir_all(dir);
}
