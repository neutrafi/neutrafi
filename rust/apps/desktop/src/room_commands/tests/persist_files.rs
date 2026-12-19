use super::*;

const MIC_FIXTURE: &str = include_str!("../../../../../fixtures/room/mic/synthetic-umik-90.txt");

#[test]
fn folder_slugs_are_lower_case_dash_joined_and_never_empty() {
    let cases = [
        ("Living Room 2!", "living-room-2"),
        ("  --a--b  ", "a-b"),
        ("a!!b", "a-b"),
        ("Ärger", "rger"),
        ("", "room"),
        ("!!!", "room"),
    ];
    for (input, want) in cases {
        assert_eq!(slug(input), want, "input {input:?}");
    }
    // Only the first 40 characters of the name count.
    let long = format!("{}{}", "a".repeat(40), "b".repeat(20));
    assert_eq!(slug(&long), "a".repeat(40));
    assert_eq!(
        slug(&format!("{}{}", "x".repeat(39), "!yes")),
        "x".repeat(39)
    );
}

#[test]
fn ir_sidecar_is_a_mono_float_wav_of_the_samples() {
    let temp = TempDir::new();
    let path = temp.path.join("impulse.wav");
    write_ir_sidecar(&path, &[0.5, -0.25, 0.0], 44_100).expect("sidecar");
    let mut reader = hound::WavReader::open(&path).expect("read back");
    let spec = reader.spec();
    assert_eq!(
        (spec.channels, spec.sample_rate, spec.bits_per_sample),
        (1, 44_100, 32)
    );
    assert_eq!(spec.sample_format, hound::SampleFormat::Float);
    let samples: Vec<f32> = reader.samples::<f32>().map(|s| s.unwrap()).collect();
    assert_eq!(samples, vec![0.5, -0.25, 0.0]);
}

#[test]
fn ir_sidecar_into_a_missing_folder_reports_the_create_step() {
    let temp = TempDir::new();
    let path = temp.path.join("missing").join("impulse.wav");
    let error = write_ir_sidecar(&path, &[1.0], 48_000).expect_err("refused");
    let value = serde_json::to_value(&error).expect("serialize");
    assert_eq!(value["code"], "io");
    assert!(value["message"]
        .as_str()
        .unwrap()
        .starts_with("create IR sidecar: "));
}

#[test]
fn no_mic_input_gives_an_uncalibrated_reference_with_no_file() {
    let temp = TempDir::new();
    let (mic, applied) = build_mic_ref(&temp.path, None).expect("no mic");
    assert_eq!(mic.model, "Uncalibrated microphone");
    assert!(mic.serial.is_none() && mic.orientation.is_none() && mic.calibration.is_none());
    assert!(!applied);
    assert!(!temp.path.join("mic").exists());
}

#[test]
fn blank_mic_fields_are_ignored_and_the_calibration_file_is_stored() {
    let temp = TempDir::new();
    let blank = RoomMicInput {
        model: Some("   ".to_string()),
        serial: Some(String::new()),
        orientation: Some("  ".to_string()),
        calibration_text: None,
    };
    let (mic, applied) = build_mic_ref(&temp.path, Some(blank)).expect("blank");
    assert_eq!(mic.model, "Uncalibrated microphone");
    assert!(mic.serial.is_none() && mic.orientation.is_none());
    assert!(!applied);

    let filled = RoomMicInput {
        model: Some("UMIK-1".to_string()),
        serial: None,
        orientation: Some("90".to_string()),
        calibration_text: Some(MIC_FIXTURE.to_string()),
    };
    let (mic, applied) = build_mic_ref(&temp.path, Some(filled)).expect("calibrated");
    assert!(applied);
    assert_eq!(mic.model, "UMIK-1");
    assert_eq!(mic.orientation.as_deref(), Some("90"));
    assert_eq!(
        mic.serial.as_deref(),
        Some("0000001"),
        "serial comes from the file"
    );
    let sidecar = mic.calibration.expect("sidecar");
    assert_eq!(sidecar.path, "mic/calibration.txt");
    assert_eq!(sidecar.sha256, sha256_hex(MIC_FIXTURE.as_bytes()));
    assert_eq!(
        fs::read_to_string(temp.path.join("mic/calibration.txt")).expect("stored"),
        MIC_FIXTURE
    );
}

#[test]
fn a_calibration_file_that_does_not_parse_is_refused_before_anything_is_written() {
    let temp = TempDir::new();
    let input = RoomMicInput {
        model: None,
        serial: None,
        orientation: None,
        calibration_text: Some("20 0\n20 1\n".to_string()),
    };
    let error = build_mic_ref(&temp.path, Some(input)).expect_err("bad calibration");
    let value = serde_json::to_value(&error).expect("serialize");
    assert_eq!(value["code"], "room.mic.line");
    assert_eq!(value["line"], 2);
    assert!(!temp.path.join("mic").exists());
}

#[test]
fn a_design_with_more_bands_than_the_schema_allows_is_refused() {
    let analysis = simulated();
    let mut design = design_for(&analysis);
    let template = design.bands[0].clone();
    while design.bands.len() <= nf_room::MAX_ROOM_FILTER_BANDS {
        design.bands.push(template.clone());
    }
    let (mic, _) = build_mic_ref(&TempDir::new().path, None).expect("mic");
    let error = build_room_profile(
        "room-test",
        &analysis,
        &design,
        Vec::new(),
        Vec::new(),
        mic,
        "2026-01-01T00:00:00Z".to_string(),
    )
    .expect_err("too many bands");
    let value = serde_json::to_value(&error).expect("serialize");
    assert_eq!(value["code"], "room.save.invalid");
    assert_eq!(
        value["message"],
        format!(
            "design has {} bands; the room schema allows {}",
            design.bands.len(),
            nf_room::MAX_ROOM_FILTER_BANDS
        )
    );
}
