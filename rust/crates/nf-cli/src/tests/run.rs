//! `ToolsCommand::run` for each subcommand: success writes the expected
//! file or returns Ok, and bad inputs return an error naming the step.

use super::*;

fn fixture(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../fixtures/headphones")
        .join(name)
}

fn run_error(command: ToolsCommand) -> String {
    format!("{:#}", command.run().unwrap_err())
}

#[test]
fn response_reports_missing_and_malformed_config() {
    let dir = temp_dir();
    let missing = dir.join("missing.txt");
    let err = run_error(ToolsCommand::Response {
        config: Some(missing),
        sample_rate: 48_000,
        points: 8,
        json: false,
    });
    assert!(err.starts_with("reading "), "{err}");

    let bad = dir.join("bad.txt");
    fs::write(&bad, "Filter: ON PK Fc 1000 Hz Gain 2 dB Q 0\n").unwrap();
    let err = run_error(ToolsCommand::Response {
        config: Some(bad),
        sample_rate: 48_000,
        points: 8,
        json: true,
    });
    assert!(err.contains("Q"), "{err}");
    fs::remove_dir_all(dir).ok();
}

#[test]
fn response_rejects_bad_sample_rate() {
    let err = run_error(ToolsCommand::Response {
        config: None,
        sample_rate: 4_000,
        points: 8,
        json: false,
    });
    assert!(err.contains("sample rate"), "{err}");
}

#[test]
fn response_runs_in_table_and_json_modes() {
    for json in [false, true] {
        ToolsCommand::Response {
            config: None,
            sample_rate: 48_000,
            points: 0,
            json,
        }
        .run()
        .unwrap();
    }
}

#[test]
fn process_wav_writes_float_output_and_reports_missing_input() {
    let dir = temp_dir();
    let input = dir.join("in.wav");
    let output = dir.join("out.wav");
    write_sine(&input, 48_000, 2, 32, hound::SampleFormat::Float);
    ToolsCommand::ProcessWav {
        config: None,
        input: input.clone(),
        output: output.clone(),
    }
    .run()
    .unwrap();
    let reader = hound::WavReader::open(&output).unwrap();
    assert_eq!(reader.spec().channels, 2);
    assert_eq!(reader.spec().sample_format, hound::SampleFormat::Float);

    let err = run_error(ToolsCommand::ProcessWav {
        config: None,
        input: dir.join("absent.wav"),
        output,
    });
    assert!(err.starts_with("opening "), "{err}");
    fs::remove_dir_all(dir).ok();
}

#[test]
fn process_wav_reports_bad_config_before_writing() {
    let dir = temp_dir();
    let input = dir.join("in.wav");
    let output = dir.join("never.wav");
    write_sine(&input, 48_000, 1, 32, hound::SampleFormat::Float);
    let config = dir.join("config.txt");
    fs::write(&config, "Filter: ON PK Fc 1000 Hz Gain 2 dB Q 0\n").unwrap();
    let err = run_error(ToolsCommand::ProcessWav {
        config: Some(config),
        input,
        output: output.clone(),
    });
    assert!(err.contains("Q"), "{err}");
    assert!(!output.exists());
    fs::remove_dir_all(dir).ok();
}

#[test]
fn apo_to_json_writes_a_loadable_eq_and_reports_missing_input() {
    let dir = temp_dir();
    let input = dir.join("eq.txt");
    let output = dir.join("eq.json");
    fs::write(
        &input,
        "Preamp: -3 dB\nFilter: ON PK Fc 1000 Hz Gain 2 dB Q 1\n",
    )
    .unwrap();
    ToolsCommand::ApoToJson {
        input,
        output: output.clone(),
    }
    .run()
    .unwrap();
    let loaded: GlobalEq = serde_json::from_str(&fs::read_to_string(&output).unwrap()).unwrap();
    assert_eq!(loaded.parametric.bands.len(), 1);
    assert_eq!(loaded.preamp_db, -3.0);

    let err = run_error(ToolsCommand::ApoToJson {
        input: dir.join("absent.txt"),
        output: dir.join("unused.json"),
    });
    assert!(err.starts_with("reading "), "{err}");
    fs::remove_dir_all(dir).ok();
}

#[test]
fn json_to_apo_exports_and_rejects_invalid_documents() {
    let dir = temp_dir();
    let json = dir.join("eq.json");
    let apo = dir.join("eq.txt");
    let eq = parse("Filter: ON PK Fc 1000 Hz Gain 2 dB Q 1\n").unwrap();
    fs::write(&json, serde_json::to_string(&eq).unwrap()).unwrap();
    ToolsCommand::JsonToApo {
        input: json,
        output: apo.clone(),
    }
    .run()
    .unwrap();
    assert!(fs::read_to_string(&apo).unwrap().contains("Filter: ON PK"));

    let not_json = dir.join("broken.json");
    fs::write(&not_json, "{ not json").unwrap();
    let err = run_error(ToolsCommand::JsonToApo {
        input: not_json,
        output: dir.join("x.txt"),
    });
    assert!(err.starts_with("parsing "), "{err}");

    let mut value: serde_json::Value = serde_json::to_value(&eq).unwrap();
    value["parametric"]["bands"][0]["frequencyHz"] = serde_json::json!(0.5);
    let invalid = dir.join("invalid.json");
    fs::write(&invalid, value.to_string()).unwrap();
    let out = dir.join("invalid.txt");
    let err = run_error(ToolsCommand::JsonToApo {
        input: invalid,
        output: out.clone(),
    });
    assert!(err.contains("frequency"), "{err}");
    assert!(!out.exists());
    fs::remove_dir_all(dir).ok();
}

#[test]
fn demo_writes_three_seconds_of_stereo_audio() {
    let dir = temp_dir();
    let path = dir.join("demo.wav");
    ToolsCommand::Demo {
        output: path.clone(),
    }
    .run()
    .unwrap();
    let reader = hound::WavReader::open(&path).unwrap();
    assert_eq!(reader.spec().channels, 2);
    assert_eq!(reader.duration(), 48_000 * 3);
    fs::remove_dir_all(dir).ok();
}

#[test]
fn profile_validate_accepts_saved_profile_and_rejects_garbage() {
    let dir = temp_dir();
    let profile = build_imported_profile(
        "Test".to_string(),
        import_file(fixture("synthetic-parametric.txt"), "Test").unwrap(),
        "any".to_string(),
        "any".to_string(),
        48_000,
        vec!["L".to_string(), "R".to_string()],
    )
    .unwrap();
    let good = dir.join("good.json");
    profile.save(&good).unwrap();
    ToolsCommand::Profile {
        command: ProfileCommand::Validate {
            file: good,
            json: false,
        },
    }
    .run()
    .unwrap();

    let bad = dir.join("bad.json");
    fs::write(&bad, "{}").unwrap();
    let err = run_error(ToolsCommand::Profile {
        command: ProfileCommand::Validate {
            file: bad,
            json: false,
        },
    });
    assert!(err.starts_with("validating "), "{err}");
    fs::remove_dir_all(dir).ok();
}

#[test]
fn target_sample_checks_parameter_ranges() {
    let base = |bass: f64, tilt: f64, treble: f64, json: bool| ToolsCommand::Target {
        command: TargetCommand::Sample {
            bass,
            tilt,
            treble,
            points: 0,
            json,
        },
    };
    base(6.0, -6.0, 0.0, false).run().unwrap();
    base(6.0, -6.0, 0.0, true).run().unwrap();
    for (bass, tilt, treble) in [(13.0, -6.0, 0.0), (6.0, -13.0, 0.0), (6.0, -6.0, 7.0)] {
        let err = run_error(base(bass, tilt, treble, false));
        assert!(err.contains("invalid target parameters"), "{err}");
    }
}

#[test]
fn headphone_import_writes_profile_and_reports_bad_source() {
    let dir = temp_dir();
    let out = dir.join("profile.json");
    ToolsCommand::Headphone {
        command: HeadphoneCommand::Import {
            file: fixture("synthetic-parametric.txt"),
            name: "My HD 600".to_string(),
            out: out.clone(),
            platform: "any".to_string(),
            device_uid: "any".to_string(),
            sample_rate: 48_000,
            channel_map: vec!["L".to_string(), "R".to_string()],
        },
    }
    .run()
    .unwrap();
    let loaded = Profile::load(&out).unwrap();
    assert_eq!(loaded.name, "My HD 600");
    assert!(matches!(loaded.correction, Correction::Headphone(_)));

    let err = run_error(ToolsCommand::Headphone {
        command: HeadphoneCommand::Import {
            file: dir.join("absent.txt"),
            name: "x".to_string(),
            out: dir.join("never.json"),
            platform: "any".to_string(),
            device_uid: "any".to_string(),
            sample_rate: 48_000,
            channel_map: vec!["L".to_string()],
        },
    });
    assert!(err.starts_with("importing "), "{err}");
    fs::remove_dir_all(dir).ok();
}

#[test]
fn a_reader_that_went_away_is_no_failure_and_a_full_disk_is() {
    assert_eq!(unread_exit_code(&io::ErrorKind::BrokenPipe.into()), 0);
    assert_eq!(unread_exit_code(&io::ErrorKind::StorageFull.into()), 1);
}
