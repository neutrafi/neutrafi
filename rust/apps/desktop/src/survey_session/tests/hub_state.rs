use super::*;
use std::fs;

fn hub_root(label: &str) -> PathBuf {
    std::env::temp_dir().join(format!(
        "nf-survey-hub-{label}-{}-{}",
        std::process::id(),
        unix_ms()
    ))
}

#[test]
fn hub_debug_names_the_folder_and_whether_a_survey_is_active() {
    let root = hub_root("debug");
    let hub = SurveyHub::new(&root);
    assert_eq!(hub.data_dir(), root.as_path());
    let text = format!("{hub:?}");
    assert!(text.contains("SurveyHub"), "{text}");
    assert!(text.contains("active: false"), "{text}");
    assert!(hub.snapshot().is_none());
    assert_eq!(hub.active_draft_id(), None);
}

#[test]
fn a_linked_survey_reports_its_draft_until_it_is_stopped() {
    let root = hub_root("linked");
    let hub = SurveyHub::new(&root);
    let ended = Arc::new(AtomicUsize::new(0));
    let ended_count = Arc::clone(&ended);
    hub.set_event_sink(Arc::new(move |event| {
        if matches!(event, SurveyEvent::SurveyEnded { .. }) {
            ended_count.fetch_add(1, Ordering::SeqCst);
        }
    }));

    hub.start_linked(
        Some("Living room".to_string()),
        Some(3),
        SweepSettings::default(),
        Some("draft-7".to_string()),
        None,
    )
    .expect("start");
    assert_eq!(hub.active_draft_id().as_deref(), Some("draft-7"));
    assert!(hub.snapshot().is_some());

    let again = hub.start(None, None);
    assert!(matches!(again, Err(SurveyError::AlreadyActive)));
    assert_eq!(hub.active_draft_id().as_deref(), Some("draft-7"));

    let stopped = hub.stop(SurveyEndReason::Cancelled).expect("stop");
    assert!(stopped.is_some());
    assert_eq!(hub.active_draft_id(), None);
    assert!(hub.snapshot().is_none());
    assert_eq!(ended.load(Ordering::SeqCst), 1);

    assert!(hub
        .stop(SurveyEndReason::Cancelled)
        .expect("idle stop")
        .is_none());
    assert_eq!(
        ended.load(Ordering::SeqCst),
        1,
        "no end event without a survey"
    );
    fs::remove_dir_all(&root).ok();
}

#[test]
fn every_survey_event_has_its_stable_tauri_name() {
    let cases = [
        (
            SurveyEvent::PhoneJoined {
                survey_id: "s".to_string(),
                point_index: 1,
                point_count: 3,
            },
            "remote-survey:phone-joined",
        ),
        (
            SurveyEvent::CaptureReceived {
                survey_id: "s".to_string(),
                point_id: "pt_001".to_string(),
                channel: CaptureChannel::Both,
                snr_db: None,
            },
            "remote-survey:capture-received",
        ),
        (
            SurveyEvent::SweepStarted {
                survey_id: "s".to_string(),
                point_id: "pt_001".to_string(),
                duration_ms: 9_520,
            },
            "remote-survey:sweep-started",
        ),
        (
            SurveyEvent::SurveyEnded {
                survey_id: "s".to_string(),
                reason: SurveyEndReason::Completed,
            },
            "remote-survey:ended",
        ),
    ];
    for (event, name) in cases {
        assert_eq!(event.event_name(), name);
    }
}
