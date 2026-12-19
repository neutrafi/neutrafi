use super::*;

fn error_pair(error: &RoomCommandError) -> (String, String) {
    let value = serde_json::to_value(error).expect("serialize");
    (
        value["code"].as_str().expect("code").to_string(),
        value["message"].as_str().expect("message").to_string(),
    )
}

fn import_error(
    path: Option<String>,
    bytes: Option<String>,
    kind: &str,
    name: Option<String>,
) -> (String, String) {
    let error = import_ir_blocking(path, bytes, kind.to_string(), name).expect_err("refused");
    error_pair(&error)
}

fn write_impulse(path: &Path, channels: &[Vec<f64>]) {
    write_impulse_wav(path, channels, DEFAULT_SAMPLE_RATE).expect("wav");
}

fn sample_impulse() -> Vec<f64> {
    impulse_in_room(0.3)
}

fn impulse_in_room(rt60_s: f64) -> Vec<f64> {
    let room = ShoeboxRoom::with_rt60(
        ShoeboxDimensions::new(4.0, 3.0, 2.5),
        rt60_s,
        Vec3::new(1.0, 1.0, 1.0),
        Vec3::new(2.6, 2.0, 1.3),
        DEFAULT_SAMPLE_RATE,
    )
    .expect("room");
    room.simulate().expect("impulse")
}

#[test]
fn import_needs_exactly_one_of_path_and_bytes() {
    let both = import_error(Some("a.wav".into()), Some("AAAA".into()), "wav", None);
    assert_eq!(
        both,
        (
            "room.import.arguments".to_string(),
            "provide either `path` or `bytes`, not both".to_string()
        )
    );
    for kind in ["wav", "rew"] {
        let neither = import_error(None, None, kind, None);
        assert_eq!(
            neither,
            (
                "room.import.arguments".to_string(),
                "provide `path` or `bytes`".to_string()
            ),
            "kind {kind}"
        );
    }
}

#[test]
fn import_refuses_unknown_kinds_and_accepts_padded_upper_case() {
    for kind in ["flac", "", "wav2"] {
        let (code, message) = import_error(None, Some("AAAA".into()), kind, None);
        assert_eq!(code, "room.import.kind");
        assert_eq!(
            message,
            format!("unsupported kind `{kind}`; expected `wav` or `rew`")
        );
    }
    let bytes = base64_encode(b"20 -3\n1000 0\n20000 -2\n");
    let rew = import_ir_blocking(None, Some(bytes), "  REW ".to_string(), None).expect("rew");
    assert_eq!(rew.kind, "rew");
}

#[test]
fn rew_bytes_that_are_not_utf8_are_refused_by_encoding_code() {
    let (code, message) = import_error(None, Some(base64_encode(&[0xff, 0xfe, 0x00])), "rew", None);
    assert_eq!(code, "room.import.encoding");
    assert_eq!(message, "REW text is not valid UTF-8");
}

#[test]
fn rew_path_reads_the_file_and_names_it_by_its_last_component() {
    let temp = TempDir::new();
    let path = temp.path.join("room-export.txt");
    fs::write(&path, "20 -3\n1000 0\n20000 -2\n").expect("write rew");
    let analysis = import_ir_blocking(
        Some(path.to_string_lossy().into_owned()),
        None,
        "rew".into(),
        None,
    )
    .expect("rew");
    assert_eq!(analysis.source, "room-export.txt");
    assert!(!analysis.ir_available);

    let missing = temp.path.join("missing.txt");
    let (code, message) = import_error(
        Some(missing.to_string_lossy().into_owned()),
        None,
        "rew",
        None,
    );
    assert_eq!(code, "io");
    assert!(
        message.starts_with("read REW text: "),
        "message was {message}"
    );
}

#[test]
fn a_supplied_name_replaces_the_source_and_drops_folder_parts() {
    let cases = [
        (Some("/Users/me/Rooms/desk.txt"), "desk.txt"),
        (Some("desk.txt"), "desk.txt"),
        (Some(""), "pasted-rew-export.txt"),
        (None, "pasted-rew-export.txt"),
    ];
    for (name, want) in cases {
        let analysis = import_ir_blocking(
            None,
            Some(base64_encode(b"20 -3\n1000 0\n20000 -2\n")),
            "rew".to_string(),
            name.map(str::to_string),
        )
        .expect("rew");
        assert_eq!(analysis.source, want, "name {name:?}");
    }
}

#[test]
fn bytes_that_are_not_a_wav_are_refused_with_the_import_code() {
    let (code, _) = import_error(
        None,
        Some(base64_encode(b"this is not a wave file")),
        "wav",
        None,
    );
    assert_eq!(code, "room.import");
}

#[test]
fn a_missing_wav_path_is_refused_with_the_import_code() {
    let temp = TempDir::new();
    let missing = temp.path.join("gone.wav");
    let (code, _) = import_error(
        Some(missing.to_string_lossy().into_owned()),
        None,
        "wav",
        None,
    );
    assert_eq!(code, "room.import");
}

#[test]
fn stereo_wav_averages_the_normalized_curve_of_each_channel() {
    let temp = TempDir::new();
    // The WAV writer takes its frame count from the first channel, so both
    // channels are padded to one length first.
    let mut left_impulse = sample_impulse();
    let mut right_impulse = impulse_in_room(0.6);
    let len = left_impulse.len().max(right_impulse.len());
    left_impulse.resize(len, 0.0);
    right_impulse.resize(len, 0.0);
    let left_path = temp.path.join("left.wav");
    let right_path = temp.path.join("right.wav");
    let stereo_path = temp.path.join("stereo.wav");
    write_impulse(&left_path, std::slice::from_ref(&left_impulse));
    write_impulse(&right_path, std::slice::from_ref(&right_impulse));
    write_impulse(&stereo_path, &[left_impulse, right_impulse]);

    let import = |path: &Path| {
        import_ir_blocking(
            Some(path.to_string_lossy().into_owned()),
            None,
            "wav".into(),
            None,
        )
        .expect("import")
    };
    let left = import(&left_path);
    let right = import(&right_path);
    let stereo = import(&stereo_path);

    assert_eq!(stereo.kind, "wav");
    assert!(stereo.ir_available);
    assert_eq!(stereo.magnitude.len(), left.magnitude.len());
    for ((average, left), right) in stereo
        .magnitude
        .iter()
        .zip(&left.magnitude)
        .zip(&right.magnitude)
    {
        assert!((average.hz - left.hz).abs() < 1e-9);
        let expected = (left.db + right.db) / 2.0;
        assert!(
            (average.db - expected).abs() < 1e-6,
            "{} Hz: stereo {} expected {}",
            average.hz,
            average.db,
            expected
        );
    }
}

#[test]
fn every_simulation_preset_alias_resolves_to_its_label() {
    let cases = [
        ("", "Simulated: Medium room"),
        ("  MEDIUM-ROOM ", "Simulated: Medium room"),
        ("small", "Simulated: Small treated room"),
        ("small-treated", "Simulated: Small treated room"),
    ];
    for (preset, source) in cases {
        let analysis = simulate_analysis(preset).expect(preset);
        assert_eq!(analysis.kind, "simulated", "preset {preset:?}");
        assert_eq!(analysis.source, source, "preset {preset:?}");
        assert!(analysis.ir_available);
    }
    let (code, message) = match simulate_analysis("cave") {
        Ok(_) => panic!("cave is not a preset"),
        Err(error) => error_pair(&error),
    };
    assert_eq!(code, "room.simulate.preset");
    assert!(message.starts_with("unknown preset `cave`;"), "{message}");
}
