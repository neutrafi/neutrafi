use super::*;
use std::fs;

/// A survey with a one-second sweep, the same short shape the ingest test uses.
fn quick_survey(label: &str) -> (ActiveSurvey, PathBuf, SweepSettings) {
    let root = std::env::temp_dir().join(format!(
        "nf-survey-capture-{label}-{}-{}",
        std::process::id(),
        unix_ms()
    ));
    let settings = SweepSettings {
        duration_s: 1.0,
        fade_s: 0.005,
        tail_ms: 500,
        ..SweepSettings::default()
    };
    let survey = ActiveSurvey::new(&root, label, 4, settings.clone(), None, None).unwrap();
    (survey, root, settings)
}

fn captured(
    survey_id: &str,
    point_id: &str,
    sample_rate_hz: u32,
    samples: Vec<f32>,
) -> CapturedPoint {
    CapturedPoint {
        survey_id: survey_id.to_string(),
        point_id: point_id.to_string(),
        sample_rate_hz,
        samples,
        sha256: "0".repeat(64),
    }
}

#[test]
fn capture_ready_names_the_survey_and_point_it_is_waiting_for() {
    let (mut survey, root, _) = quick_survey("ready");
    let (request, _reply) = survey.request(ask("p0", CaptureChannel::Left)).unwrap();

    let stale = survey
        .capture_ready("some-other-survey", &request.point_id)
        .unwrap_err();
    assert!(matches!(stale.code, ErrorCode::SurveyNotActive));

    let unknown = survey.capture_ready(&request.survey_id, "p9").unwrap_err();
    assert!(matches!(unknown.code, ErrorCode::CaptureRejected));
    assert_eq!(
        unknown.message,
        "The desktop is not waiting for that capture."
    );

    let started = survey
        .capture_ready(&request.survey_id, &request.point_id)
        .unwrap();
    assert!(started.is_some(), "the first ready starts the sweep");
    let repeated = survey
        .capture_ready(&request.survey_id, &request.point_id)
        .unwrap();
    assert!(
        repeated.is_none(),
        "a retried ready does not start a second sweep"
    );
    let _ = fs::remove_dir_all(root);
}

#[test]
fn a_playback_failure_cancels_the_request_and_tells_the_phone_why() {
    let (mut survey, root, _) = quick_survey("playback");
    let (request, reply) = survey.request(ask("p0", CaptureChannel::Left)).unwrap();
    let report = PlaybackReport {
        start_host_time_ns: Some(1),
        started_at_ms: unix_ms(),
        duration_ms: 6_020,
    };

    survey.playback_finished("p9", Ok(report));
    assert_eq!(
        survey.pending.as_ref().map(|p| p.phase),
        Some(CapturePhase::Ready)
    );

    survey.playback_finished(&request.point_id, Ok(report));
    assert_eq!(
        survey.pending.as_ref().map(|p| p.phase),
        Some(CapturePhase::Uploading)
    );

    survey.playback_finished(
        &request.point_id,
        Err(SurveyError::Playback {
            code: "measure.backend".to_string(),
            message: "speaker unplugged".to_string(),
        }),
    );
    assert!(survey.pending.is_none());
    match reply.recv().expect("reply") {
        Err(SurveyError::Playback { code, message }) => {
            assert_eq!(
                (code.as_str(), message.as_str()),
                ("measure.backend", "speaker unplugged")
            );
        }
        other => panic!("expected a playback error, got {other:?}"),
    }
    let _ = fs::remove_dir_all(root);
}

#[test]
fn malformed_phone_audio_is_refused_and_the_request_fails_with_the_same_reason() {
    let cases: Vec<(u32, Vec<f32>, &str)> = vec![
        (
            44_100,
            vec![0.1; 64],
            "The capture must be 48 kHz mono audio.",
        ),
        (
            CAPTURE_SAMPLE_RATE_HZ,
            Vec::new(),
            "The capture arrived with no audio samples.",
        ),
        (
            CAPTURE_SAMPLE_RATE_HZ,
            vec![0.1, f32::NAN, 0.2],
            "The capture contained a non-finite sample.",
        ),
    ];
    let (mut survey, root, _) = quick_survey("malformed");
    for (index, (rate, samples, reason)) in cases.into_iter().enumerate() {
        let point = format!("p{index}");
        let (request, reply) = survey.request(ask(&point, CaptureChannel::Left)).unwrap();
        let error = survey
            .capture_complete(captured(
                &request.survey_id,
                &request.point_id,
                rate,
                samples,
            ))
            .unwrap_err();
        assert!(matches!(error.code, ErrorCode::CaptureRejected), "{reason}");
        assert_eq!(error.message, reason);
        assert!(
            survey.pending.is_none(),
            "a refused capture ends the request"
        );
        match reply.recv().expect("reply") {
            Err(SurveyError::CaptureFailed(message)) => assert_eq!(message, reason),
            other => panic!("expected a capture failure, got {other:?}"),
        }
    }
    let _ = fs::remove_dir_all(root);
}

#[test]
fn a_capture_for_another_survey_or_point_leaves_the_pending_request_alone() {
    let (mut survey, root, _) = quick_survey("wrong-ids");
    let (request, _reply) = survey.request(ask("p0", CaptureChannel::Left)).unwrap();

    let other_survey = survey
        .capture_complete(captured(
            "not-this-survey",
            &request.point_id,
            CAPTURE_SAMPLE_RATE_HZ,
            vec![0.1; 8],
        ))
        .unwrap_err();
    assert!(matches!(other_survey.code, ErrorCode::SurveyNotActive));

    let other_point = survey
        .capture_complete(captured(
            &request.survey_id,
            "p9",
            CAPTURE_SAMPLE_RATE_HZ,
            vec![0.1; 8],
        ))
        .unwrap_err();
    assert!(matches!(other_point.code, ErrorCode::CaptureRejected));
    assert_eq!(
        survey.pending.as_ref().map(|p| p.request_id.clone()),
        Some(request.point_id.clone())
    );
    let _ = fs::remove_dir_all(root);
}

#[test]
fn a_valid_capture_with_no_store_attached_is_an_internal_error() {
    let (mut survey, root, settings) = quick_survey("no-sink");
    let (request, reply) = survey.request(ask("p0", CaptureChannel::Left)).unwrap();
    let sweep = Sweep::new(settings.spec()).unwrap();
    let recording = simulate_phone_capture(sweep.samples(), request.duration_ms, 0.0, 0.0, 7);

    let error = survey
        .capture_complete(captured(
            &request.survey_id,
            &request.point_id,
            CAPTURE_SAMPLE_RATE_HZ,
            recording,
        ))
        .unwrap_err();
    assert!(matches!(error.code, ErrorCode::Internal));
    assert_eq!(error.message, "The desktop cannot store captures.");
    assert!(reply.recv().expect("reply").is_err());
    let _ = fs::remove_dir_all(root);
}

#[test]
fn a_phone_that_removes_the_room_noise_is_refused_and_nothing_is_stored() {
    let (mut survey, root, settings) = quick_survey("suppressed");
    storing(&mut survey, &root);
    let (request, _reply) = survey.request(ask("p0", CaptureChannel::Left)).unwrap();
    let sweep = Sweep::new(settings.spec()).unwrap();
    let marked = nf_room::timing::marked_sweep(&sweep);
    let mut recording = simulate_phone_capture(&marked.samples, request.duration_ms, 400.0, 0.0, 7);
    // The suppressor closes completely until the first timing mark arrives.
    recording[..400 * 48].fill(0.0);

    let error = survey
        .capture_complete(captured(
            &request.survey_id,
            &request.point_id,
            CAPTURE_SAMPLE_RATE_HZ,
            recording,
        ))
        .expect_err("a processed recording must not pass");
    assert!(matches!(error.code, ErrorCode::CaptureRejected));
    assert!(
        error.message.contains("noise suppression"),
        "{}",
        error.message
    );
    let store = crate::capture_store::CaptureStore::with_root(&root);
    assert!(store.load_survey("draft-test").unwrap().restored.is_empty());
    let _ = fs::remove_dir_all(root);
}

#[test]
fn a_recording_too_short_to_locate_a_response_is_refused_with_the_reason() {
    let (mut survey, root, _) = quick_survey("short");
    storing(&mut survey, &root);
    let (request, _reply) = survey.request(ask("p0", CaptureChannel::Left)).unwrap();
    let error = survey
        .capture_complete(captured(
            &request.survey_id,
            &request.point_id,
            CAPTURE_SAMPLE_RATE_HZ,
            vec![0.1; 16],
        ))
        .unwrap_err();
    assert!(matches!(error.code, ErrorCode::CaptureRejected));
    assert_eq!(error.message, "the deconvolved capture is empty");
    let _ = fs::remove_dir_all(root);
}
