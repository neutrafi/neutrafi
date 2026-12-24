use super::*;
use std::sync::mpsc::TryRecvError;

fn pt(index: usize) -> CaptureSummary {
    restored_point("unused", &format!("pt_{index:03}"))
}

#[test]
fn a_phone_join_with_no_survey_running_is_refused() {
    let root = restart_root("no-survey");
    let hub = SurveyHub::new(&root);
    let error = hub
        .join("dev_any", None, SurveyRole::PhoneMic)
        .expect_err("nothing to join");
    assert_eq!(error.code, ErrorCode::SurveyNotActive);
    let _ = std::fs::remove_dir_all(root);
}

#[test]
fn ready_without_a_survey_is_refused_before_any_sweep_starts() {
    let root = restart_root("ready-none");
    let hub = Arc::new(SurveyHub::new(&root));
    let error = hub
        .capture_ready("survey-x", "p0.left.0")
        .expect_err("no survey");
    assert_eq!(error.code, ErrorCode::SurveyNotActive);
    let _ = std::fs::remove_dir_all(root);
}

#[test]
fn a_phone_leaving_fails_only_the_request_of_its_own_survey() {
    let root = restart_root("phone-left");
    let hub = SurveyHub::new(&root);
    let started = hub
        .start_with_sweep(Some("Left early".into()), Some(3), SweepSettings::default())
        .unwrap();
    hub.join("phone-test", None, SurveyRole::PhoneMic).unwrap();
    let (request, reply) = hub
        .request_capture(ask("p0", CaptureChannel::Left))
        .unwrap();

    hub.phone_left("some-other-survey");
    assert!(matches!(reply.try_recv(), Err(TryRecvError::Empty)));

    hub.phone_left(&started.survey_id);
    match reply.recv().expect("reply") {
        Err(SurveyError::PhoneLeft) => {}
        other => panic!("expected PhoneLeft, got {other:?}"),
    }
    assert_eq!(request.survey_id, started.survey_id);
    assert!(hub
        .current
        .lock()
        .unwrap()
        .as_ref()
        .unwrap()
        .pending
        .is_none());
    let _ = std::fs::remove_dir_all(root);
}

#[test]
fn a_phone_can_redo_a_take_of_a_complete_restarted_survey() {
    let root = restart_root("completed");
    let settings = SweepSettings {
        duration_s: 1.0,
        fade_s: 0.005,
        tail_ms: 500,
        ..SweepSettings::default()
    };
    let hub = SurveyHub::new(&root);
    hub.start_linked(
        None,
        Some(3),
        settings.clone(),
        Some("draft-done".into()),
        Some(PIN.into()),
    )
    .unwrap();
    hub.join("dev_owner", None, SurveyRole::PhoneMic).unwrap();
    drop(hub);
    let hub = SurveyHub::new(&root);
    let link = survey_link::find_for_draft(&root, "draft-done").unwrap();
    let resumed = hub
        .resume(link, &[pt(1), pt(2), pt(3)], PIN)
        .expect("resume every position");
    assert!(resumed.completed);

    let hint = hub.resume_hint("dev_owner").expect("offered to the phone");
    assert!(hint.active);
    assert_eq!((hint.point_index, hint.point_count), (3, 3));
    hub.join("dev_owner", None, SurveyRole::PhoneMic)
        .expect("the phone may join a complete survey");

    let mut slot = hub.current.lock().unwrap();
    let survey = slot.as_mut().unwrap();
    storing(survey, &root);
    let (request, reply) = survey.request(ask("p1", CaptureChannel::Left)).unwrap();
    assert!(survey
        .capture_ready(&request.survey_id, &request.point_id)
        .expect("the sweep plays")
        .is_some());
    let sweep = Sweep::new(settings.spec()).unwrap();
    let recording = simulate_phone_capture(sweep.samples(), request.duration_ms, 60.0, 0.0, 7);
    let outcome = survey
        .capture_complete(CapturedPoint {
            survey_id: request.survey_id.clone(),
            point_id: request.point_id.clone(),
            sample_rate_hz: CAPTURE_SAMPLE_RATE_HZ,
            samples: recording,
            sha256: "0".repeat(64),
        })
        .expect("the new take is accepted");
    assert!(outcome.result.accepted);
    let done = reply.recv().unwrap().expect("stored take");
    assert_eq!(done.summary.point_id, "p1");
    assert!(survey.completed(), "a redo leaves the survey complete");
    drop(slot);
    let _ = std::fs::remove_dir_all(root);
}

#[test]
fn a_phone_can_record_the_speaker_that_a_restart_left_out() {
    let root = restart_root("one-speaker");
    let hub = SurveyHub::new(&root);
    hub.start_linked(
        None,
        Some(3),
        SweepSettings::default(),
        Some("draft-left".into()),
        Some(PIN.into()),
    )
    .unwrap();
    hub.join("dev_owner", None, SurveyRole::PhoneMic).unwrap();
    // The desktop restarts during the last sweep: spot 3 has its left speaker only.
    drop(hub);
    let hub = SurveyHub::new(&root);
    let link = survey_link::find_for_draft(&root, "draft-left").unwrap();
    let left_only = CaptureSummary {
        channel: CaptureChannel::Left,
        ..pt(3)
    };
    let resumed = hub.resume(link, &[pt(1), pt(2), left_only], PIN).unwrap();
    assert!(!resumed.completed);
    assert_eq!(resumed.point_index, 3);
    hub.join("dev_owner", None, SurveyRole::PhoneMic)
        .expect("the phone records the right speaker");
    // The phone is still offered this survey after another restart.
    drop(hub);
    assert!(SurveyHub::new(&root).resume_hint("dev_owner").is_some());
    let _ = std::fs::remove_dir_all(root);
}

#[test]
fn a_resumed_link_that_has_expired_since_resume_stops_the_phone() {
    let root = restart_root("expired-live");
    let hub = SurveyHub::new(&root);
    hub.start_linked(
        None,
        Some(3),
        SweepSettings::default(),
        Some("draft-live".into()),
        Some(PIN.into()),
    )
    .unwrap();
    hub.join("dev_owner", None, SurveyRole::PhoneMic).unwrap();
    drop(hub);
    let hub = SurveyHub::new(&root);
    let link = survey_link::find_for_draft(&root, "draft-live").unwrap();
    hub.resume(link, &[], PIN).unwrap();
    hub.current
        .lock()
        .unwrap()
        .as_mut()
        .unwrap()
        .link
        .updated_at_ms = 0;
    let error = hub
        .join("dev_owner", None, SurveyRole::PhoneMic)
        .expect_err("expired link");
    assert_eq!(error.code, ErrorCode::SurveyNotActive);
    assert!(error.message.contains("expired"), "{}", error.message);
    let _ = std::fs::remove_dir_all(root);
}

#[test]
fn a_pairing_that_cannot_be_saved_is_an_internal_error_not_a_join() {
    let root = restart_root("unsaved");
    let hub = SurveyHub::new(&root);
    hub.start_linked(
        None,
        Some(3),
        SweepSettings::default(),
        Some("draft-unsaved".into()),
        Some(PIN.into()),
    )
    .unwrap();
    hub.join("dev_owner", None, SurveyRole::PhoneMic).unwrap();
    drop(hub);
    let hub = SurveyHub::new(&root);
    let link = survey_link::find_for_draft(&root, "draft-unsaved").unwrap();
    hub.resume(link, &[], PIN).unwrap();
    // The folder the pairing is saved in becomes a plain file.
    std::fs::remove_dir_all(&root).unwrap();
    std::fs::write(&root, b"not a folder").unwrap();

    let error = hub
        .join("dev_owner", None, SurveyRole::PhoneMic)
        .expect_err("pairing cannot be saved");
    assert_eq!(error.code, ErrorCode::Internal);
    assert_eq!(
        error.message,
        "The desktop could not save the phone pairing. Try again."
    );
    let snapshot = hub.snapshot().unwrap();
    assert!(!snapshot.phone_joined);
    assert_eq!(
        snapshot.join_rejection.as_deref(),
        Some(error.message.as_str())
    );
    let _ = std::fs::remove_file(&root);
}

#[test]
fn a_saved_measurement_is_not_offered_again_after_a_quit() {
    let root = restart_root("saved");
    let hub = SurveyHub::new(&root);
    hub.start_linked(
        None,
        Some(3),
        SweepSettings::default(),
        Some("draft-saved".into()),
        Some(PIN.into()),
    )
    .unwrap();
    hub.join("dev_owner", None, SurveyRole::PhoneMic).unwrap();
    hub.forget_link().unwrap();
    hub.join("dev_owner", None, SurveyRole::PhoneMic)
        .expect("the phone still shows the last page");
    drop(hub);
    assert_eq!(SurveyHub::new(&root).resume_hint("dev_owner"), None);
    let _ = std::fs::remove_dir_all(root);
}

#[test]
fn the_survey_can_be_read_while_a_recording_is_computed() {
    let root = restart_root("busy");
    let hub = SurveyHub::new(&root);
    let store = Arc::new(crate::capture_store::CaptureStore::with_root(&root));
    hub.set_capture_sink(Arc::new(move |capture| {
        crate::capture_store::store_phone_capture(&store, capture)
    }));
    let settings = SweepSettings {
        duration_s: 1.0,
        fade_s: 0.005,
        tail_ms: 500,
        ..SweepSettings::default()
    };
    hub.start_with_sweep(None, Some(3), settings.clone())
        .unwrap();
    let (request, reply) = hub
        .request_capture(ask("p0", CaptureChannel::Left))
        .unwrap();
    let sweep = Sweep::new(settings.spec()).unwrap();
    let marked = nf_room::timing::marked_sweep(&sweep);
    let capture = CapturedPoint {
        survey_id: request.survey_id.clone(),
        point_id: request.point_id.clone(),
        sample_rate_hz: CAPTURE_SAMPLE_RATE_HZ,
        samples: simulate_phone_capture(&marked.samples, request.duration_ms, 60.0, 40.0, 7),
        sha256: "0".repeat(64),
    };

    let working = AtomicBool::new(true);
    let (total, longest_wait) = std::thread::scope(|scope| {
        let reader = scope.spawn(|| {
            let mut longest = std::time::Duration::ZERO;
            while working.load(Ordering::SeqCst) {
                let asked = std::time::Instant::now();
                assert!(hub.snapshot().is_some());
                longest = longest.max(asked.elapsed());
                std::thread::sleep(std::time::Duration::from_millis(1));
            }
            longest
        });
        let started = std::time::Instant::now();
        let outcome = hub.capture_complete(capture);
        let total = started.elapsed();
        working.store(false, Ordering::SeqCst);
        assert!(outcome.expect("accepted").result.accepted);
        (total, reader.join().unwrap())
    });
    println!("computed in {total:?}, the longest read took {longest_wait:?}");
    assert!(reply.recv().unwrap().is_ok());
    assert!(
        longest_wait < total / 2,
        "a read took {longest_wait:?} of {total:?}"
    );
    let _ = std::fs::remove_dir_all(root);
}
