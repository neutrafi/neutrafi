use super::*;

use std::sync::atomic::AtomicUsize;

mod active_capture;
mod hub_state;
mod phone_paths;
mod pure_helpers;
mod sweep_settings;

#[test]
fn sweep_settings_request_the_protocol_duration() {
    let sweep = SweepSettings::default();
    sweep.validate().unwrap();
    assert_eq!(sweep.capture_duration_ms(), 9_520);
}

#[test]
fn guidance_is_valid_for_every_point_and_completion() {
    let mut survey = ActiveSurvey::new(
        std::env::temp_dir().join("nf-survey-guidance"),
        "Test",
        9,
        SweepSettings::default(),
        None,
        None,
    )
    .unwrap();
    for index in 0..9 {
        assert_eq!(survey.status().point_index, index + 1);
        let guidance = survey.guidance();
        assert_eq!(guidance.point_index, index + 1);
        assert_eq!(guidance.point_count, 9);
        assert!(!guidance.guidance.text.is_empty());
        assert!(guidance.guidance.text.len() <= 160);
        assert!(guidance.next_point.id.starts_with("pt_"));
        assert!(guidance.map.points.len() == 9);
        survey.current += 1;
    }
    survey.current = 8;
    survey.completed = true;
    let guidance = survey.guidance();
    assert_eq!(guidance.guidance.action, GuidanceAction::Done);
}

fn ask(point_id: &str, channel: CaptureChannel) -> CaptureAsk {
    CaptureAsk {
        draft_id: "draft-test".to_string(),
        point_id: point_id.to_string(),
        channel,
        label: format!("Spot {point_id}"),
        output_uid: "survey-output".to_string(),
        output_route: vec![0],
        level_dbfs: -20.0,
        keep_live_processing: false,
    }
}

fn storing(survey: &mut ActiveSurvey, root: &Path) {
    let store = Arc::new(crate::capture_store::CaptureStore::with_root(root));
    survey.capture_sink = Some(Arc::new(move |capture| {
        crate::capture_store::store_phone_capture(&store, capture)
    }));
}

#[test]
fn joining_offers_no_capture_and_requests_go_one_at_a_time() {
    let root = restart_root("lead");
    let mut survey =
        ActiveSurvey::new(&root, "Lead", 3, SweepSettings::default(), None, None).unwrap();
    let session = survey
        .join("phone", None, SurveyRole::PhoneMic)
        .expect("join");
    assert!(session.capture_request.is_none(), "the desktop leads");
    let (request, reply) = survey.request(ask("p0", CaptureChannel::Right)).unwrap();
    assert_eq!(request.point_id, "p0.right.1");
    assert_eq!(request.output_route, Some(vec![0]));
    assert!(matches!(
        survey.request(ask("p1", CaptureChannel::Left)),
        Err(SurveyError::CaptureBusy)
    ));
    assert_eq!(
        survey.cancel_pending(SurveyError::CaptureCancelled),
        Some(request.point_id.clone())
    );
    assert!(matches!(
        reply.recv().unwrap(),
        Err(SurveyError::CaptureCancelled)
    ));
    // A cancelled request's late upload is refused.
    let late = CapturedPoint {
        survey_id: request.survey_id.clone(),
        point_id: request.point_id,
        sample_rate_hz: CAPTURE_SAMPLE_RATE_HZ,
        samples: vec![0.0; 16],
        sha256: "0".repeat(64),
    };
    assert_eq!(
        survey.capture_complete(late).unwrap_err().code,
        ErrorCode::CaptureRejected
    );
    // The same spot can be asked for again, under a new wire id.
    let (again, _) = survey.request(ask("p0", CaptureChannel::Right)).unwrap();
    assert_eq!(again.point_id, "p0.right.2");
    let _ = std::fs::remove_dir_all(root);
}

#[test]
fn events_serialize_camel_case_for_the_tauri_ui() {
    let event = SurveyEvent::PhoneJoined {
        survey_id: "srv_test".to_string(),
        point_index: 1,
        point_count: 9,
    };
    let value = serde_json::to_value(&event).unwrap();
    assert_eq!(value["type"], "phoneJoined");
    assert_eq!(value["surveyId"], "srv_test");
    assert_eq!(value["pointCount"], 9);
}

#[test]
fn sweep_started_serializes_for_the_tauri_ui() {
    let event = SurveyEvent::SweepStarted {
        survey_id: "srv_test".to_string(),
        point_id: "p0".to_string(),
        duration_ms: 6_020,
    };
    assert_eq!(event.event_name(), "remote-survey:sweep-started");
    let value = serde_json::to_value(&event).unwrap();
    assert_eq!(value["type"], "sweepStarted");
    assert_eq!(value["pointId"], "p0");
    assert_eq!(value["durationMs"], 6_020);
}

fn simulate_phone_capture(
    samples: &[f64],
    duration_ms: u32,
    latency_ms: f64,
    drift_ppm: f64,
    seed: u64,
) -> Vec<f32> {
    let sample_rate = CAPTURE_SAMPLE_RATE_HZ as usize;
    let total = duration_ms as usize * sample_rate / 1_000;
    let scale = 1.0 + drift_ppm / 1_000_000.0;
    let latency = latency_ms * sample_rate as f64 / 1_000.0;
    let mut state = seed.max(1);
    let mut next_noise = move || {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        (state as f64 / u64::MAX as f64) * 2.0 - 1.0
    };
    let mut recording = vec![0.0_f32; total];
    for (index, slot) in recording.iter_mut().enumerate() {
        let position = (index as f64 - latency) / scale;
        let signal = if position >= 0.0 && position < (samples.len() - 1) as f64 {
            let left = position.floor() as usize;
            let fraction = position - left as f64;
            0.3 * (samples[left] * (1.0 - fraction) + samples[left + 1] * fraction)
        } else {
            0.0
        };
        *slot = (signal + 0.0015 * next_noise()) as f32;
    }
    recording
}

#[test]
fn phone_capture_with_latency_drift_and_noise_recovers_the_ir() {
    let root = std::env::temp_dir().join(format!(
        "nf-survey-ingest-{}-{}",
        std::process::id(),
        unix_ms()
    ));
    let settings = SweepSettings {
        duration_s: 1.0,
        fade_s: 0.005,
        tail_ms: 500,
        ..SweepSettings::default()
    };
    let mut survey =
        ActiveSurvey::new(&root, "Phone ingest", 4, settings.clone(), None, None).unwrap();
    storing(&mut survey, &root);
    let sweep = Sweep::new(settings.spec()).unwrap();
    // Deterministic pseudo-random latency in 0..800 ms per case, plus the
    // boundary cases; nothing in the ingest path may trust the timestamp.
    let mut latency_state = 0x5eed_1234_u64;
    let mut next_latency_ms = || {
        latency_state ^= latency_state << 13;
        latency_state ^= latency_state >> 7;
        latency_state ^= latency_state << 17;
        (latency_state % 800_000) as f64 / 1_000.0
    };
    let cases = [
        (0.0, 0.0),
        (next_latency_ms(), 40.0),
        (next_latency_ms(), 25.0),
        (799.9, 140.0),
    ];
    for (case, (latency_ms, drift_ppm)) in cases.into_iter().enumerate() {
        let (request, reply) = survey
            .request(ask(&format!("p{case}"), CaptureChannel::Left))
            .unwrap();
        assert_eq!(request.duration_ms, 6_020);
        let recording = simulate_phone_capture(
            sweep.samples(),
            request.duration_ms,
            latency_ms,
            drift_ppm,
            0x5eed + case as u64,
        );
        let capture = CapturedPoint {
            survey_id: request.survey_id.clone(),
            point_id: request.point_id.clone(),
            sample_rate_hz: CAPTURE_SAMPLE_RATE_HZ,
            samples: recording,
            sha256: "0".repeat(64),
        };
        let outcome = survey.capture_complete(capture).expect("capture accepted");
        assert!(outcome.result.accepted);
        assert!(
            outcome.capture_request.is_none(),
            "no capture follows on its own"
        );
        let done = reply.recv().unwrap().expect("stored capture");
        assert_eq!(done.summary.handle, format!("draft-test/p{case}/left"));
        let store = crate::capture_store::CaptureStore::with_root(&root);
        let restored = store.load_survey("draft-test").unwrap();
        assert_eq!(restored.restored.len(), case + 1);
        assert!(restored.failures.is_empty());
        assert!(
            outcome.result.metrics.snr_db > 12.0,
            "case {case} snr {}",
            outcome.result.metrics.snr_db
        );
        if drift_ppm > 100.0 {
            assert!(outcome.result.warning.is_some(), "expected a drift warning");
            let ppm = outcome.result.metrics.drift_ppm.expect("drift ppm");
            assert!((ppm - drift_ppm).abs() < 30.0, "case {case} drift {ppm}");
        }
        let onset = done.onset_delay_samples;
        let expected_onset = latency_ms * 48.0;
        assert!(
            (onset - expected_onset).abs() < 24.0,
            "case {case}: onset {onset} expected {expected_onset}"
        );
        let ir = store
            .resolve("draft-test", std::slice::from_ref(&done.summary.handle))
            .unwrap()
            .remove(0);
        let (peak, _) = ir.samples.iter().enumerate().fold(
            (0_usize, 0.0_f64),
            |(best, value), (index, sample)| {
                if sample.abs() > value {
                    (index, sample.abs())
                } else {
                    (best, value)
                }
            },
        );
        let expected_peak = expected_onset.min(9_600.0);
        assert!(
            (peak as f64 - expected_peak).abs() < 20.0,
            "case {case}: windowed IR peak {peak} expected {expected_peak}"
        );
    }
    assert!(!survey.completed(), "only the desktop ends the survey");
    let _ = std::fs::remove_dir_all(root);
}

#[test]
fn timing_marks_correct_phone_drift() {
    let root = std::env::temp_dir().join(format!(
        "nf-survey-marks-{}-{}",
        std::process::id(),
        unix_ms()
    ));
    let settings = SweepSettings {
        duration_s: 1.0,
        fade_s: 0.005,
        tail_ms: 500,
        ..SweepSettings::default()
    };
    let mut survey =
        ActiveSurvey::new(&root, "Phone marks", 4, settings.clone(), None, None).unwrap();
    storing(&mut survey, &root);
    let sweep = Sweep::new(settings.spec()).unwrap();
    let marked = nf_room::timing::marked_sweep(&sweep);
    for (case, drift_ppm) in [140.0, -45.0].into_iter().enumerate() {
        let (request, reply) = survey
            .request(ask(&format!("p{case}"), CaptureChannel::Both))
            .unwrap();
        assert_eq!(request.duration_ms, 6_020);
        let latency_ms = 120.0;
        let recording = simulate_phone_capture(
            &marked.samples,
            request.duration_ms,
            latency_ms,
            drift_ppm,
            0x3a7c + case as u64,
        );
        let capture = CapturedPoint {
            survey_id: request.survey_id.clone(),
            point_id: request.point_id.clone(),
            sample_rate_hz: CAPTURE_SAMPLE_RATE_HZ,
            samples: recording,
            sha256: "0".repeat(64),
        };
        let outcome = survey.capture_complete(capture).expect("capture accepted");
        assert!(outcome.result.accepted);
        let ppm = outcome.result.metrics.drift_ppm.expect("drift ppm");
        assert!(
            (ppm - drift_ppm).abs() < 2.0,
            "case {case}: drift {ppm}, expected {drift_ppm}"
        );
        assert!(
            outcome.result.warning.is_none(),
            "corrected drift must not warn"
        );
        let onset = reply.recv().unwrap().expect("stored").onset_delay_samples;
        // After correction the sweep starts where the playback clock put it.
        let expected = latency_ms * 48.0 / (1.0 + drift_ppm * 1e-6) + marked.sweep_start as f64;
        assert!(
            (onset - expected).abs() < 24.0,
            "case {case}: onset {onset} expected {expected}"
        );
    }
    let _ = std::fs::remove_dir_all(root);
}

#[test]
fn capture_ready_runs_the_playback_sink_and_reaches_uploading() {
    let root = std::env::temp_dir().join(format!(
        "nf-survey-playback-{}-{}",
        std::process::id(),
        unix_ms()
    ));
    let hub = SurveyHub::new(&root);
    let played = Arc::new(AtomicUsize::new(0));
    let play_count = Arc::clone(&played);
    hub.set_playback_sink(Arc::new(move |settings, ask, _stop| {
        assert_eq!(settings.output_route, Some(vec![3]));
        assert_eq!(ask.output_uid, "survey-output");
        assert_eq!(ask.level_dbfs, -32.0);
        assert!(
            ask.keep_live_processing,
            "a verification sweep keeps the new filter on"
        );
        play_count.fetch_add(1, Ordering::SeqCst);
        Ok(PlaybackReport {
            start_host_time_ns: Some(42_000_000),
            started_at_ms: unix_ms(),
            duration_ms: settings.capture_duration_ms(),
        })
    }));
    let snapshot = hub
        .start_with_sweep(
            Some("Playback".to_string()),
            Some(3),
            SweepSettings {
                output_route: Some(vec![2, 3]),
                ..SweepSettings::default()
            },
        )
        .unwrap();
    let session = hub.join("phone-test", None, SurveyRole::PhoneMic).unwrap();
    assert!(session.capture_request.is_none());
    let (request, _reply) = hub
        .request_capture(CaptureAsk {
            output_route: vec![3],
            level_dbfs: -32.0,
            keep_live_processing: true,
            ..ask("p0-verify", CaptureChannel::Right)
        })
        .unwrap();
    assert_eq!(request.output_route, Some(vec![3]));
    hub.capture_ready(&snapshot.survey_id, &request.point_id)
        .unwrap();
    // A retried capture_ready does not play a second sweep.
    hub.capture_ready(&snapshot.survey_id, &request.point_id)
        .unwrap();
    let phase = || {
        hub.current
            .lock()
            .unwrap()
            .as_ref()
            .and_then(|survey| survey.pending.as_ref().map(|pending| pending.phase))
    };
    for _ in 0..200 {
        if phase() == Some(CapturePhase::Uploading) {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    assert_eq!(phase(), Some(CapturePhase::Uploading));
    assert_eq!(played.load(Ordering::SeqCst), 1);
    let _ = std::fs::remove_dir_all(root);
}

#[test]
fn cancelling_stops_the_playing_sweep_before_the_next_one_starts() {
    let root = restart_root("cancel-sweep");
    let hub = SurveyHub::new(&root);
    // Each sweep runs until it is stopped; the log records start and end.
    let log = Arc::new(Mutex::new(Vec::<String>::new()));
    let sink_log = Arc::clone(&log);
    hub.set_playback_sink(Arc::new(move |settings, _ask, stop| {
        sink_log.lock().unwrap().push("start".to_string());
        for _ in 0..400 {
            if stop.is_stopped() {
                sink_log.lock().unwrap().push("stopped".to_string());
                return Err(SurveyError::CaptureCancelled);
            }
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        sink_log.lock().unwrap().push("finished".to_string());
        Ok(PlaybackReport {
            start_host_time_ns: None,
            started_at_ms: unix_ms(),
            duration_ms: settings.capture_duration_ms(),
        })
    }));
    let snapshot = hub
        .start_with_sweep(
            Some("Cancel".to_string()),
            Some(3),
            SweepSettings::default(),
        )
        .unwrap();
    hub.join("phone-test", None, SurveyRole::PhoneMic).unwrap();
    let wait_for = |entries: usize| {
        for _ in 0..400 {
            if log.lock().unwrap().len() >= entries {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        log.lock().unwrap().clone()
    };

    let (first, first_reply) = hub
        .request_capture(ask("p0", CaptureChannel::Left))
        .unwrap();
    hub.capture_ready(&snapshot.survey_id, &first.point_id)
        .unwrap();
    assert_eq!(wait_for(1), ["start"]);
    assert_eq!(
        hub.cancel_capture(SurveyError::CaptureCancelled),
        Some((snapshot.survey_id.clone(), first.point_id.clone()))
    );
    assert!(matches!(
        first_reply.recv().unwrap(),
        Err(SurveyError::CaptureCancelled)
    ));

    // The next request's sweep starts only after the cancelled one stopped.
    let (second, _second_reply) = hub
        .request_capture(ask("p0", CaptureChannel::Left))
        .unwrap();
    assert_ne!(second.point_id, first.point_id);
    hub.capture_ready(&snapshot.survey_id, &second.point_id)
        .unwrap();
    assert_eq!(wait_for(3), ["start", "stopped", "start"]);

    // Stopping the survey stops the sweep that is playing.
    hub.stop(SurveyEndReason::DesktopEnded).unwrap();
    assert_eq!(wait_for(4), ["start", "stopped", "start", "stopped"]);
    let _ = std::fs::remove_dir_all(root);
}

fn restart_root(label: &str) -> std::path::PathBuf {
    std::env::temp_dir().join(format!(
        "nf-survey-resume-{label}-{}-{}",
        std::process::id(),
        unix_ms()
    ))
}

fn restored_point(survey_id: &str, point_id: &str) -> CaptureSummary {
    use crate::capture_store::CaptureChannel;
    CaptureSummary {
        handle: format!("{survey_id}/{point_id}/both"),
        survey_id: survey_id.to_string(),
        point_id: point_id.to_string(),
        channel: CaptureChannel::Both,
        label: point_id.to_string(),
        sample_rate: CAPTURE_SAMPLE_RATE_HZ,
        samples: 4_096,
        peak_db: -6.0,
        level_db: -30.0,
        snr_db: Some(40.0),
        rt60_s: None,
        direct_delay_ms: Some(2.0),
        clipped: false,
        drift_ppm: None,
        drift_warning: None,
        preview: Vec::new(),
        upload_sha256: None,
        captured_at_ms: None,
    }
}

const PIN: &str = "sha256:0000000000000000000000000000000000000000000000000000000000000000";

#[test]
fn paired_phone_reconnects_to_the_resumed_survey_at_the_next_position() {
    let root = restart_root("bind");
    let hub = SurveyHub::new(&root);
    let started = hub
        .start_linked(
            Some("Living room".into()),
            Some(3),
            SweepSettings::default(),
            Some("draft-1".into()),
            Some(PIN.into()),
        )
        .unwrap();
    let survey_id = started.survey_id.clone();
    hub.join("dev_paired", None, SurveyRole::PhoneMic).unwrap();
    // Desktop restarts: the live hub is gone, only the saved link remains.
    drop(hub);

    let hub = SurveyHub::new(&root);
    let hint = hub
        .resume_hint("dev_paired")
        .expect("saved survey for this phone");
    assert_eq!(hint.survey_id, survey_id);
    assert_eq!(hint.point_index, 1);
    assert!(!hint.active, "not live until the wizard resumes it");
    assert!(hub.resume_hint("dev_stranger").is_none());
    assert!(hub.join("dev_paired", None, SurveyRole::PhoneMic).is_err());

    let link = survey_link::find_for_draft(&root, "draft-1").expect("link by draft");
    assert_eq!(link.survey_id, survey_id);
    let resumed = hub
        .resume(link, &[restored_point(&survey_id, "pt_001")], PIN)
        .unwrap();
    assert!(resumed.resumed);
    assert!(resumed.points[0].captured);
    assert!(!resumed.points[1].captured);

    let session = hub.join("dev_paired", None, SurveyRole::PhoneMic).unwrap();
    assert!(
        session.capture_request.is_none(),
        "a rejoin waits for the desktop"
    );
    let snapshot = hub.snapshot().unwrap();
    assert!(snapshot.phone_joined);
    assert_eq!(snapshot.join_rejection, None);
    assert_eq!(snapshot.point_index, 2);
    let _ = std::fs::remove_dir_all(root);
}

#[test]
fn unpaired_phone_is_refused_with_a_reason_on_a_resumed_survey() {
    let root = restart_root("refuse");
    let hub = SurveyHub::new(&root);
    let started = hub
        .start_linked(
            None,
            Some(3),
            SweepSettings::default(),
            Some("draft-2".into()),
            Some(PIN.into()),
        )
        .unwrap();
    hub.join("dev_owner", None, SurveyRole::PhoneMic).unwrap();
    drop(hub);

    let hub = SurveyHub::new(&root);
    let link = survey_link::find_for_draft(&root, "draft-2").unwrap();
    hub.resume(link, &[], PIN).unwrap();
    let error = hub
        .join("dev_other", None, SurveyRole::PhoneMic)
        .expect_err("a different phone must not join a resumed survey");
    assert_eq!(error.code, ErrorCode::PermissionDenied);
    assert!(error.message.contains("not paired"), "{}", error.message);
    let snapshot = hub.snapshot().unwrap();
    assert_eq!(
        snapshot.join_rejection.as_deref(),
        Some(error.message.as_str())
    );
    assert!(!snapshot.phone_joined);
    assert_eq!(snapshot.survey_id, started.survey_id);
    let _ = std::fs::remove_dir_all(root);
}

#[test]
fn expired_and_re_keyed_links_are_refused_before_any_restore() {
    let root = restart_root("expired");
    let hub = SurveyHub::new(&root);
    let started = hub
        .start_linked(
            None,
            Some(3),
            SweepSettings::default(),
            Some("draft-3".into()),
            Some(PIN.into()),
        )
        .unwrap();
    hub.join("dev_owner", None, SurveyRole::PhoneMic).unwrap();
    drop(hub);

    let mut link = survey_link::load(&root, &started.survey_id)
        .unwrap()
        .unwrap();
    let hub = SurveyHub::new(&root);
    let other_pin = "sha256:1111111111111111111111111111111111111111111111111111111111111111";
    assert!(matches!(
        hub.resume(link.clone(), &[], other_pin),
        Err(SurveyError::Link(LinkError::PinChanged))
    ));
    link.updated_at_ms = 0;
    let refused = hub.resume(link, &[], PIN).expect_err("stale link");
    assert!(matches!(refused, SurveyError::Link(LinkError::Expired)));
    assert!(refused.to_string().contains("expired"));
    assert!(hub.snapshot().is_none(), "nothing is armed after a refusal");
    let _ = std::fs::remove_dir_all(root);
}
