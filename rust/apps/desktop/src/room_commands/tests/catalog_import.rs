use super::*;

#[test]
fn room_target_has_no_ear_gain_bell() {
    let params = TargetParams::default();
    let room = room_target_db(&params, 3_000.0);
    let no_bell =
        nf_target::response_db_with_shape(&params, &TargetShape { ear_gain_db: 0.0 }, 3_000.0);
    assert!((room - no_bell).abs() < 1e-9);
    assert!(nf_target::response_db(&params, 3_000.0) - room > 2.0);
}

#[test]
fn target_catalog_has_fifteen_entries_and_one_default() {
    let catalog = room_target_catalog();
    assert_eq!(catalog.len(), 15);
    let defaults: Vec<&str> = catalog
        .iter()
        .filter(|entry| entry.default)
        .map(|entry| entry.id)
        .collect();
    assert_eq!(defaults, vec!["livingRoomWarm"]);
}

#[test]
fn target_curve_covers_20_hz_to_20_khz_in_96_points() {
    let points = room_target_curve(RoomTargetSpec::default()).expect("default curve");
    assert_eq!(points.len(), 96);
    assert!((points.first().expect("first").hz - 20.0).abs() < 1e-9);
    assert!((points.last().expect("last").hz - 20_000.0).abs() < 1e-6);
    assert!(points
        .iter()
        .all(|point| point.hz.is_finite() && point.db.is_finite()));
    let near_1k = points
        .iter()
        .min_by(|left, right| {
            (left.hz - 1_000.0)
                .abs()
                .total_cmp(&(right.hz - 1_000.0).abs())
        })
        .expect("point near 1 kHz");
    assert!(near_1k.db.abs() < 0.3, "near 1 kHz: {}", near_1k.db);
}

#[test]
fn target_curve_rejects_an_invalid_fine_tune() {
    let error = room_target_curve(RoomTargetSpec {
        fine_tune: nf_target::room::FineTune {
            bass_db: 99.0,
            treble_db: 0.0,
        },
        ..RoomTargetSpec::default()
    })
    .unwrap_err();
    assert_eq!(error.code, "room.target.invalid");
}

#[test]
fn parse_curve_returns_points_and_export_round_trips() {
    let curve =
        room_target_parse_curve("* house\n20 6\n1000 0\n20000 -3\n".to_string()).expect("curve");
    assert_eq!(curve.points.len(), 3);
    let text = room_target_export_curve(curve.clone()).expect("export");
    assert!(text.starts_with('*'));
    assert_eq!(
        room_target_parse_curve(text).expect("again").points.len(),
        3
    );
}

#[test]
fn parse_curve_reports_the_parser_message() {
    let error = room_target_parse_curve("20 6\n1000 0\nnot a number\n".to_string()).unwrap_err();
    assert_eq!(error.code, "room.target.curve");
    assert_eq!(error.line, Some(3));
    assert!(error.message.contains("line 3"), "{}", error.message);
    let error = room_target_parse_curve("1000 0\n".to_string()).unwrap_err();
    assert_eq!(error.code, "room.target.curve");
    assert!(
        error.message.contains("at least 2 points"),
        "{}",
        error.message
    );
}

#[test]
fn export_curve_rejects_an_invalid_curve() {
    let error = room_target_export_curve(CustomCurve {
        points: vec![nf_target::curve_file::CurvePoint { hz: 1.0, db: 0.0 }],
    })
    .unwrap_err();
    assert_eq!(error.code, "room.target.curve");
}

#[test]
fn target_curve_follows_a_custom_curve() {
    let custom = room_target_parse_curve("20 4\n1000 0\n20000 -6\n".to_string()).expect("curve");
    let spec = RoomTargetSpec {
        custom: Some(custom.clone()),
        ..RoomTargetSpec::default()
    };
    let points = room_target_curve(spec).expect("curve");
    // Its treble falls faster than its bass, so 0 dB is a little above 1 kHz's level.
    let shift = points[0].db - 4.0;
    assert!((0.17..0.18).contains(&shift), "{shift}");
    assert!((points[95].db + 6.0 - shift).abs() < 1e-6);
}

#[test]
fn simulates_a_room_and_reports_real_metrics() {
    let analysis = simulated();
    assert_eq!(analysis.kind, "simulated");
    assert!(analysis.ir_available);
    assert!(analysis.direct_delay_ms.unwrap() > 0.0);
    assert!(analysis.snr_db.unwrap() > 10.0);
    assert!(!analysis.rt60_bands.is_empty());
    assert!(analysis.magnitude.len() >= 100);
    assert!(analysis.magnitude.iter().all(|point| point.db.is_finite()));
    assert!(analysis
        .rt60
        .and_then(|rt60| rt60.rt60_s)
        .is_some_and(|rt60| (0.2..=0.8).contains(&rt60)));
}

#[test]
fn designs_within_caps_and_improves_low_mid_deviation() {
    let analysis = simulated();
    let design = design_for(&analysis);
    assert!(!design.bands.is_empty());
    assert!(design.bands.len() <= 16);
    assert!(design
        .bands
        .iter()
        .all(|band| band.gain_db >= -12.0 - 1e-6 && band.gain_db <= 6.0 + 1e-6));
    // The curve is the real response of the bands; the fit scales its bells by
    // their gain, which is right to a few hundredths of a dB at the caps.
    assert!(design
        .correction
        .iter()
        .all(|point| point.db >= -12.05 && point.db <= 6.05));
    assert!(design.preamp_db <= 0.0);
    assert!(design.deviation_after.rms_100_300_db < design.deviation_before.rms_100_300_db);
    assert_eq!(design.corrected.len(), design.correction.len());
    assert!(design.corrected.len() <= design.measured.len());
    assert!(design.corrected.len() >= 8);
}

#[test]
fn rejects_unknown_simulation_presets_and_missing_design_inputs() {
    assert!(simulate_analysis("no-such-room").is_err());
    let error =
        design_blocking(None, None, TargetParams::default(), None, false, None, None).unwrap_err();
    assert_eq!(error.code, "room.design.no_analysis");
}

#[test]
fn analyses_rew_fixture_as_magnitude_only() {
    let text = include_str!("../../../../../fixtures/room/rew/synthetic-response.txt");
    let analysis = analyze_rew_text(text, "synthetic-response.txt".to_string()).expect("rew");
    assert_eq!(analysis.kind, "rew");
    assert!(!analysis.ir_available);
    assert!(analysis.direct.is_none());
    assert!(analysis.rt60.is_none());
    assert!(analysis.rt60_bands.is_empty());
    assert!(analysis.magnitude.len() >= 2);
    assert!(analysis.magnitude.iter().all(|point| point.db.is_finite()));
    let reference = nf_room::reference_level_db(|hz| interpolate_curve(&analysis.magnitude, hz));
    assert!(reference.expect("reference").abs() < 1e-6);
}

#[test]
fn line_numbered_rew_errors_keep_the_line() {
    let error = analyze_rew_text("20 -1\n20 0\n", "bad.txt".to_string()).unwrap_err();
    assert_eq!(error.code, "room.import.line");
    assert_eq!(error.line, Some(2));
}

#[test]
fn imports_a_wav_path_and_reports_analysis() {
    let temp = TempDir::new();
    let path = temp.path.join("impulse.wav");
    let room = ShoeboxRoom::with_rt60(
        ShoeboxDimensions::new(4.0, 3.0, 2.5),
        0.3,
        Vec3::new(1.0, 1.0, 1.0),
        Vec3::new(2.6, 2.0, 1.3),
        DEFAULT_SAMPLE_RATE,
    )
    .expect("room");
    let impulse = room.simulate().expect("impulse");
    write_ir_sidecar(&path, &impulse, DEFAULT_SAMPLE_RATE).expect("wav");
    let analysis = import_ir_blocking(
        Some(path.to_string_lossy().into_owned()),
        None,
        "wav".to_string(),
        None,
    )
    .expect("import");
    assert_eq!(analysis.kind, "wav");
    assert!(analysis.ir_available);
    assert!(analysis.direct_delay_samples.unwrap() > 0.0);
    assert!(analysis.magnitude.len() >= 100);
}

#[test]
fn imports_wav_bytes_from_base64() {
    let temp = TempDir::new();
    let path = temp.path.join("source.wav");
    let room = ShoeboxRoom::with_rt60(
        ShoeboxDimensions::new(4.0, 3.0, 2.5),
        0.3,
        Vec3::new(1.0, 1.0, 1.0),
        Vec3::new(2.6, 2.0, 1.3),
        DEFAULT_SAMPLE_RATE,
    )
    .expect("room");
    let impulse = room.simulate().expect("impulse");
    write_ir_sidecar(&path, &impulse, DEFAULT_SAMPLE_RATE).expect("wav");
    let bytes = fs::read(&path).expect("read wav");
    let encoded = base64_encode(&bytes);
    let analysis = import_ir_blocking(
        None,
        Some(encoded),
        "wav".to_string(),
        Some("C:\\Rooms\\living-room.wav".replace('\\', "/")),
    )
    .expect("import bytes");
    assert!(analysis.ir_available);
    assert_eq!(analysis.source, "living-room.wav");

    let rew = import_ir_blocking(
        None,
        Some(base64_encode(b"20 -3\n1000 0\n20000 -2\n")),
        "rew".to_string(),
        Some("desk.txt".to_string()),
    )
    .expect("import rew bytes");
    assert_eq!(rew.source, "desk.txt");
}

#[test]
fn decodes_base64_with_padding_and_whitespace() {
    assert_eq!(decode_base64("TWFu").unwrap(), b"Man");
    assert_eq!(decode_base64("TQ==").unwrap(), b"M");
    assert_eq!(decode_base64("T W\nF u").unwrap(), b"Man");
    assert!(decode_base64("!!!!").is_err());
}
