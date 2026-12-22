use super::*;

const SYNTHETIC_UMIK: &str = include_str!("../../../../../fixtures/room/mic/synthetic-umik-90.txt");

fn raw_capture(
    point: &str,
    sample_rate: u32,
    channel: CaptureChannel,
) -> crate::capture_store::NewCapture {
    let mut samples = vec![0.0; 8192];
    samples[200] = 1.0;
    crate::capture_store::NewCapture {
        survey_id: "survey-phone".to_string(),
        point_id: point.to_string(),
        label: format!("Point {point}"),
        channel,
        sample_rate,
        samples,
        arrival_ms: None,
        clipped: false,
        drift_ppm: None,
        drift_warning: None,
    }
}

#[test]
fn mic_import_command_reports_the_same_summary_as_the_shared_parser() {
    let summary = room_mic_import(SYNTHETIC_UMIK.to_string()).expect("import");
    let shared = mic_summary(SYNTHETIC_UMIK).expect("shared parser");
    assert_eq!(summary.sha256, shared.sha256);
    assert_eq!(summary.point_count, shared.point_count);
    assert_eq!(summary.serial.as_deref(), Some("0000001"));

    let error = room_mic_import("20 0\n20 1\n".to_string()).unwrap_err();
    assert_eq!(error.code, "room.mic.line");
    assert_eq!(error.line, Some(2));
}

#[test]
fn a_mic_file_without_the_1_khz_reference_is_refused_as_a_mic_error() {
    let error = mic_summary("20 0\n40 0\n").unwrap_err();
    assert_eq!(error.code, "room.mic");
    assert!(error.message.contains("1 kHz"), "{}", error.message);
}

#[test]
fn phone_transfer_needs_more_than_one_take_pair() {
    let store = CaptureStore::new();
    let reference = insert_impulse_capture(
        &store,
        "survey-phone",
        "ref-1",
        "Ref 1",
        CaptureChannel::Left,
    );
    let phone = insert_impulse_capture(
        &store,
        "survey-phone",
        "phone-1",
        "Phone 1",
        CaptureChannel::Left,
    );
    let request = PhoneTransferRequest {
        survey_id: "survey-phone".to_string(),
        reference_handles: vec![reference],
        phone_handles: vec![phone],
        reference_mic_text: None,
        phone_name: "Test phone".to_string(),
    };
    let error = phone_transfer_blocking(&store, &request).unwrap_err();
    assert_eq!(error.code, "room.phone_transfer");
    assert!(error.message.contains("got 1"), "{}", error.message);
}

#[test]
fn phone_transfer_refuses_references_recorded_at_mixed_rates() {
    let store = CaptureStore::new();
    let fast = store
        .insert(raw_capture(
            "ref-1",
            DEFAULT_SAMPLE_RATE,
            CaptureChannel::Left,
        ))
        .expect("48 kHz reference")
        .handle;
    let slow = store
        .insert(raw_capture("ref-2", 44_100, CaptureChannel::Left))
        .expect("44.1 kHz reference")
        .handle;
    let phones: Vec<String> = ["phone-1", "phone-2"]
        .iter()
        .map(|point| {
            insert_impulse_capture(&store, "survey-phone", point, point, CaptureChannel::Left)
        })
        .collect();
    let request = PhoneTransferRequest {
        survey_id: "survey-phone".to_string(),
        reference_handles: vec![fast, slow],
        phone_handles: phones,
        reference_mic_text: None,
        phone_name: "Test phone".to_string(),
    };
    let error = phone_transfer_blocking(&store, &request).unwrap_err();
    assert_eq!(error.code, "room.phone_transfer.sample_rate");
}
