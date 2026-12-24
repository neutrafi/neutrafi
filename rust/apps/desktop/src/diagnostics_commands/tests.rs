use super::*;

use nf_devices::{sample_output, sample_process_with_object, FakeBackend};
use serde_json::json;

mod labels;
mod verdicts;

fn redactor() -> Redactor {
    Redactor::new(Some("/Users/alex"), Some("alex"))
}

fn arrival(delay_ms: f64, snr: Option<f64>) -> ChannelArrival {
    ChannelArrival {
        direct_delay_ms: delay_ms,
        loopback_delay_ms: None,
        snr_db: snr,
        peak_dbfs: -18.0,
        clipped: false,
        too_quiet: false,
    }
}

fn check(id: &str, status: &str) -> CheckInput {
    CheckInput {
        id: id.to_string(),
        title: format!("Check {id}"),
        status: status.to_string(),
        summary: format!("Summary for {id}"),
        answer: None,
        details: json!({ "ok": true }),
    }
}

fn app() -> AppInfo {
    AppInfo {
        name: "Neutrafi".to_string(),
        version: "0.1.0".to_string(),
    }
}

fn system() -> SystemInfo {
    SystemInfo {
        platform: "macOS".to_string(),
        os_version: "15.4".to_string(),
        arch: "aarch64".to_string(),
    }
}

#[test]
fn redaction_replaces_home_user_and_email_and_keeps_similar_words() {
    let redactor = redactor();
    assert_eq!(
        redactor.apply("saved to /Users/alex/Documents/report.md"),
        "saved to ~/Documents/report.md"
    );
    assert_eq!(redactor.apply("Alex's Mac"), "<user>'s Mac");
    assert_eq!(redactor.apply("ALEX-Studio"), "ALEX-Studio");
    assert_eq!(
        redactor.apply("/Users/alexandra/file"),
        "/Users/alexandra/file"
    );
    assert_eq!(
        redactor.apply("contact alex@example.com now"),
        "contact <email> now"
    );
    assert_eq!(redactor.apply("line one\nline two"), "line one\nline two");
}

#[test]
fn redactor_falls_back_to_the_home_folder_name() {
    let redactor = Redactor::new(Some("/Users/sam"), None);
    assert_eq!(redactor.apply("sam was here"), "<user> was here");
}

#[test]
fn sanitiser_strips_identifiers_and_serials_at_every_depth() {
    let value = sanitize_value(&sample_details(), &redactor());
    assert!(value.get("uid").is_none());
    assert_eq!(value["name"], json!("Studio"));
    assert!(value["nested"].get("serialNumber").is_none());
    assert_eq!(value["nested"]["note"], json!("~/notes"));
}

#[test]
fn report_never_contains_uids_home_or_user_names() {
    let mut check_with_uid = check("devices", "pass");
    check_with_uid.details = json!({
        "devices": [{ "uid": "AppleUSBAudio:SECRET", "name": "alex USB", "path": "/Users/alex/x" }]
    });
    check_with_uid.summary = "Looked at /Users/alex/Music".to_string();
    let report = build_report(
        &[check_with_uid],
        app(),
        system(),
        &redactor(),
        "2026-11-20T10:00:00Z".to_string(),
    );
    let json = serde_json::to_string(&report).expect("json");
    let markdown = render_markdown(&report);
    for text in [&json, &markdown] {
        assert!(!text.contains("SECRET"), "uid leaked");
        assert!(!text.contains("/Users/alex"), "home leaked");
        assert!(!text.contains("alex USB"), "user name leaked");
    }
    assert!(json.contains("<user> USB"));
}

#[test]
fn status_normalisation_and_overall_aggregation() {
    assert_eq!(normalize_status("pass"), "pass");
    assert_eq!(normalize_status("weird"), "notRun");
    assert_eq!(overall_status(&["pass", "pass"]), "pass");
    assert_eq!(overall_status(&["pass", "fail", "skipped"]), "fail");
    assert_eq!(overall_status(&["pass", "skipped"]), "incomplete");
    assert_eq!(overall_status(&[]), "incomplete");
}

#[test]
fn build_report_normalises_statuses_and_counts_overall() {
    let report = build_report(
        &[check("a", "pass"), check("b", "bogus")],
        app(),
        system(),
        &redactor(),
        "t".to_string(),
    );
    assert_eq!(report.overall, "incomplete");
    assert_eq!(report.checks[1].status, "notRun");
    assert_eq!(report.schema, "neutrafi.hardware-check/1");
}

#[test]
fn markdown_lists_every_check_and_collapses_raw_details() {
    let mut observed = check("sweep", "pass");
    observed.answer = Some("I heard it".to_string());
    let report = build_report(&[observed], app(), system(), &redactor(), "t".to_string());
    let markdown = render_markdown(&report);
    assert!(markdown.starts_with("# Neutrafi hardware check"));
    assert!(markdown.contains("## Check sweep - PASS"));
    assert!(markdown.contains("User observation: I heard it"));
    assert!(markdown.contains("<details>"));
    assert!(markdown.contains("- OS: macOS 15.4, aarch64"));
}

#[test]
fn short_report_says_no_check_ran() {
    let report = Report {
        schema: "neutrafi.report/1".to_string(),
        generated_at: "2026-12-19T10:00:00Z".to_string(),
        app: AppInfo {
            name: "neutrafi".to_string(),
            version: "0.1.0".to_string(),
        },
        system: SystemInfo {
            platform: "Linux".to_string(),
            os_version: "Arch Linux".to_string(),
            arch: "x86_64".to_string(),
        },
        overall: "notRun".to_string(),
        checks: Vec::new(),
        dropouts: dropout_counters::status(),
    };
    let markdown = render_markdown(&report);
    assert!(markdown.starts_with("# Neutrafi report"));
    assert!(markdown.contains("No hardware check was run"));
    assert!(markdown.contains("- OS: Linux Arch Linux, x86_64"));
}

#[test]
fn os_release_prefers_pretty_name() {
    let text = "NAME=\"Arch Linux\"\nPRETTY_NAME=\"Arch Linux\"\nID=arch\n";
    assert_eq!(parse_os_release(text).as_deref(), Some("Arch Linux"));
    let bare = "NAME=Ubuntu\nVERSION_ID=\"24.04\"\n";
    assert_eq!(parse_os_release(bare).as_deref(), Some("Ubuntu 24.04"));
    assert_eq!(parse_os_release("ID=x\n"), None);
    assert_eq!(parse_os_release(""), None);
}

#[test]
fn bundle_path_gets_zip_and_refuses_bad_paths() {
    let temp = std::env::temp_dir();
    let temp_str = temp.to_string_lossy().into_owned();
    let zip = resolve_bundle_path(&format!("{temp_str}/report.zip"), None).expect("zip");
    assert_eq!(zip, temp.join("report.zip"));
    let added = resolve_bundle_path(&format!("{temp_str}/report"), None).expect("added");
    assert_eq!(added, temp.join("report.zip"));
    assert!(resolve_bundle_path("relative/report.zip", None).is_err());
    assert!(resolve_bundle_path("~/x.zip", None).is_err());
    assert!(resolve_bundle_path("/definitely/not/a/folder/report.zip", None).is_err());
    assert!(resolve_bundle_path(&format!("{temp_str}/../report.zip"), None).is_err());
    assert!(resolve_bundle_path(&format!("{temp_str}/.zip"), None).is_err());
}

#[test]
fn iso_utc_matches_known_timestamps() {
    assert_eq!(iso_utc(0), "1970-01-01T00:00:00Z");
    assert_eq!(iso_utc(1_700_000_000), "2023-11-14T22:13:20Z");
    assert_eq!(iso_utc(951_782_400), "2000-02-29T00:00:00Z");
}

#[test]
fn probe_level_moves_toward_the_middle_of_the_range() {
    assert!((probe_level(0.5, 0.01) - 0.51).abs() < 1e-6);
    assert!((probe_level(0.8, 0.01) - 0.79).abs() < 1e-6);
    assert!((probe_level(0.0, 0.01) - 0.01).abs() < 1e-6);
    assert!((probe_level(1.0, 0.01) - 0.99).abs() < 1e-6);
}

#[test]
fn volume_round_trip_steps_and_restores_a_writable_output() {
    let mut device = sample_output("out-1", "Desk speakers");
    device.volume = Some(nf_devices::DeviceVolume {
        level: 0.40,
        writable: true,
        path: "hardware".to_string(),
    });
    let backend = FakeBackend::with_devices(vec![device]);
    let probe = volume_round_trip(&backend, "out-1");
    assert_eq!(probe.status, "pass", "{}", probe.detail);
    assert_eq!(probe.original_percent, Some(40.0));
    assert_eq!(probe.probe_percent, Some(41.0));
    assert_eq!(probe.restored_percent, Some(40.0));
    let level = backend
        .get_volume("out-1")
        .expect("read")
        .expect("volume")
        .level;
    assert!((level - 0.40).abs() < 1e-6, "restored level {level}");
}

#[test]
fn volume_round_trip_skips_read_only_and_missing_controls() {
    let mut read_only = sample_output("ro", "Read only");
    read_only.volume = Some(nf_devices::DeviceVolume {
        level: 0.5,
        writable: false,
        path: "hardware".to_string(),
    });
    let mut none = sample_output("none", "No control");
    none.volume = None;
    let backend = FakeBackend::with_devices(vec![read_only, none]);
    assert_eq!(volume_round_trip(&backend, "ro").status, "skipped");
    assert_eq!(volume_round_trip(&backend, "none").status, "skipped");
}

#[test]
fn devices_verdict_fails_without_an_output_and_keeps_the_probe_detail() {
    let mut input = sample_output("in", "Mic");
    input.kind = DeviceKind::Input;
    input.output_channels = 0;
    input.input_channels = 1;
    let rows = device_rows(&[input]);
    let verdict = devices_verdict(rows, None);
    assert_eq!(verdict.status, "fail");
    assert!(verdict.summary.contains("No output device"));

    let outputs = device_rows(&[sample_output("out", "Speakers")]);
    let probe = VolumeProbe {
        status: "pass".to_string(),
        detail: "Stepped and restored.".to_string(),
        original_percent: Some(50.0),
        probe_percent: Some(49.0),
        restored_percent: Some(50.0),
    };
    let verdict = devices_verdict(outputs, Some(probe));
    assert_eq!(verdict.status, "pass");
    assert!(verdict.summary.ends_with("Stepped and restored."));
    assert_eq!(
        verdict.devices[0].volume.as_ref().map(|v| v.level_percent),
        Some(50.0)
    );
}

#[test]
fn sweep_request_validation_caps_level_and_channels() {
    let good = SweepRequest {
        output_uid: "out".to_string(),
        channels: vec![0, 1],
        level_dbfs: -30.0,
    };
    assert!(validate_sweep_request(&good).is_ok());
    let loud = SweepRequest {
        level_dbfs: -3.0,
        ..good.clone()
    };
    assert!(validate_sweep_request(&loud).is_err());
    let quiet_enough = SweepRequest {
        level_dbfs: -60.0,
        ..good.clone()
    };
    assert!(validate_sweep_request(&quiet_enough).is_ok());
    let duplicate = SweepRequest {
        channels: vec![1, 1],
        ..good.clone()
    };
    assert!(validate_sweep_request(&duplicate).is_err());
    let none = SweepRequest {
        channels: vec![],
        ..good.clone()
    };
    assert!(validate_sweep_request(&none).is_err());
    let no_device = SweepRequest {
        output_uid: " ".to_string(),
        ..good
    };
    assert!(validate_sweep_request(&no_device).is_err());
}

#[test]
fn loopback_request_rejects_identical_channels_and_loud_levels() {
    let good = LoopbackRequest {
        input_uid: "in".to_string(),
        input_channel: 0,
        output_uid: "out".to_string(),
        left_channel: 0,
        right_channel: 1,
        loopback_channel: None,
        level_dbfs: -30.0,
    };
    assert!(validate_loopback_request(&good).is_ok());
    assert!(validate_loopback_request(&LoopbackRequest {
        right_channel: 0,
        ..good.clone()
    })
    .is_err());
    assert!(validate_loopback_request(&LoopbackRequest {
        level_dbfs: 0.0,
        ..good
    })
    .is_err());
}

#[test]
fn loopback_arrivals_from_a_synthetic_impulse_response_show_the_offset() {
    let sample_rate = 48_000;
    let left_ir = synthetic_ir(4_800);
    let mut right_ir = vec![0.0; 48];
    right_ir.extend_from_slice(&left_ir);
    right_ir.truncate(4_800);
    let left_analysis = nf_room::analysis::analyze(&left_ir, sample_rate).expect("left analysis");
    let right_analysis =
        nf_room::analysis::analyze(&right_ir, sample_rate).expect("right analysis");
    let left = arrival_from_samples(
        left_analysis.direct.delay_samples,
        left_analysis.snr_db,
        Some(0.0),
        sample_rate,
        -20.0,
        false,
        false,
    );
    let right = arrival_from_samples(
        right_analysis.direct.delay_samples,
        right_analysis.snr_db,
        Some(0.0),
        sample_rate,
        -20.0,
        false,
        false,
    );
    // The right channel is 48 samples (1 ms) later.
    let verdict = summarize_loopback(&left, &right);
    assert!(
        (verdict.arrival_difference_ms.expect("a reference") - 1.0).abs() < 0.05,
        "{verdict:?}"
    );
    assert_eq!(verdict.status, "pass", "{:?}", verdict.warnings);
    assert!(verdict.warnings.is_empty());
}

#[test]
fn loopback_verdict_fails_on_clipping_quiet_or_noisy_takes() {
    let good = arrival(3.0, Some(40.0));
    let clipped = ChannelArrival {
        clipped: true,
        ..good.clone()
    };
    assert_eq!(summarize_loopback(&good, &clipped).status, "fail");
    let quiet = ChannelArrival {
        too_quiet: true,
        ..good.clone()
    };
    assert_eq!(summarize_loopback(&quiet, &good).status, "fail");
    let noisy = arrival(3.0, Some(12.0));
    let verdict = summarize_loopback(&good, &noisy);
    assert_eq!(verdict.status, "fail");
    assert!(verdict.warnings.iter().any(|w| w.contains("below 20 dB")));
}

#[test]
fn loopback_large_arrival_difference_is_a_warning_not_a_failure() {
    let on_reference = |delay_ms| ChannelArrival {
        loopback_delay_ms: Some(1.0),
        ..arrival(delay_ms, Some(40.0))
    };
    let verdict = summarize_loopback(&on_reference(3.0), &on_reference(30.0));
    assert_eq!(verdict.status, "pass");
    assert!(verdict
        .warnings
        .iter()
        .any(|w| w.contains("Align arrival times")));
}

#[test]
fn the_start_of_each_run_is_not_an_arrival_difference() {
    // The same path twice: the second run only started 7 ms later.
    let first = arrival(3.0, Some(40.0));
    let second = arrival(10.0, Some(40.0));
    let verdict = summarize_loopback(&first, &second);
    assert_eq!(verdict.arrival_difference_ms, None);
    assert!(!verdict.summary.contains("arrival"), "{}", verdict.summary);

    // A loopback reference in both runs takes the start out.
    let with = |take: ChannelArrival, reference_ms| ChannelArrival {
        loopback_delay_ms: Some(reference_ms),
        ..take
    };
    let verdict = summarize_loopback(&with(first, 1.0), &with(second, 8.0));
    assert_eq!(verdict.arrival_difference_ms, Some(0.0));
}

#[test]
fn loopback_latency_prefers_the_loopback_reference_when_present() {
    let mut left = arrival(3.0, Some(40.0));
    left.loopback_delay_ms = Some(5.0);
    let right = arrival(3.0, Some(40.0));
    let verdict = summarize_loopback(&left, &right);
    assert!((verdict.latency_ms - 4.0).abs() < 1e-9);
}

#[test]
fn correction_path_completes_with_delay_and_crossfade_on_a_private_stage() {
    let verdict = correction_verdict().expect("correction");
    assert_eq!(verdict.status, "pass", "{}", verdict.summary);
    assert_eq!(verdict.channel_delay_ms, [0.0, 1.0]);
    assert!(verdict.crossfade_completed);
    assert!(verdict.crossfade_settle_ms <= f64::from(nf_correction::BYPASS_CROSSFADE_MS) + 2.0);
    assert!(verdict.bypass_engaged && verdict.bypass_released);
}

#[test]
fn exclusion_candidates_are_unique_running_outputs_sorted_by_name() {
    let mut silent = sample_process_with_object("com.example.silent", "Silent", 3, 9);
    silent.running_output = false;
    let processes = vec![
        sample_process_with_object("com.example.zed", "Zed", 1, 7),
        sample_process_with_object("COM.Example.Music", "Music", 2, 8),
        sample_process_with_object("com.example.music", "Music helper", 4, 10),
        silent,
    ];
    let candidates = exclusion_candidates(&processes);
    let ids: Vec<&str> = candidates.iter().map(|c| c.identifier.as_str()).collect();
    assert_eq!(ids, vec!["COM.Example.Music", "com.example.zed"]);
}

#[test]
fn a_report_names_only_the_app_that_was_checked() {
    let processes = vec![
        sample_process_with_object("com.example.player", "Player", 1, 42),
        sample_process_with_object("com.example.private", "Private chat", 2, 43),
    ];
    let verdict = exclusion_verdict(Some("com.example.player"), &processes, true, true, true);
    assert_eq!(verdict.candidates.len(), 2);
    let mut exclusion = check("exclusion", "pass");
    exclusion.details = serde_json::to_value(&verdict).expect("details");
    let report = build_report(&[exclusion], app(), system(), &redactor(), "t".to_string());
    let json = serde_json::to_string(&report).expect("json");
    assert!(!json.contains("com.example.private"), "{json}");
    assert!(!json.contains("Private chat"), "{json}");
    assert_eq!(
        report.checks[0].details["identifier"],
        json!("com.example.player")
    );
}

#[test]
fn exclusion_status_reports_applied_only_when_the_live_tap_excludes_it() {
    let processes = vec![sample_process_with_object(
        "com.example.player",
        "Player",
        1,
        42,
    )];
    let applied = exclusion_verdict(Some("com.example.player"), &processes, true, true, true);
    assert_eq!(applied.status, "pass", "{}", applied.summary);
    assert_eq!(applied.process_objects, 1);

    let no_tap = exclusion_verdict(Some("com.example.player"), &processes, true, false, false);
    assert_eq!(no_tap.status, "skipped");
    assert!(no_tap.running);

    let not_listed = exclusion_verdict(Some("com.example.player"), &processes, true, true, false);
    assert_eq!(not_listed.status, "skipped");

    let absent = exclusion_verdict(Some("com.example.absent"), &processes, true, true, true);
    assert_eq!(absent.status, "skipped");
    assert!(!absent.running);

    let unsupported = exclusion_verdict(Some("com.example.player"), &processes, false, true, true);
    assert_eq!(unsupported.status, "skipped");
    assert!(unsupported.summary.contains("14.4"));

    let nothing = exclusion_verdict(None, &processes, true, true, true);
    assert_eq!(nothing.status, "skipped");
    assert_eq!(nothing.candidates.len(), 1);
}

#[test]
fn survey_roundtrip_saves_reloads_checksums_and_deletes() {
    let root = std::env::temp_dir().join(format!("nf-hardware-check-test-{}", unix_millis()));
    let check = survey_roundtrip(&root, "hardware-check-test").expect("roundtrip");
    assert_eq!(check.status, "pass", "{}", check.summary);
    assert_eq!(check.restored, 1);
    assert_eq!(check.restore_failures, 0);
    assert!(check.sha256_matches);
    assert!(check.deleted);
    assert_eq!(check.samples, 4_096);
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn phone_verdict_explains_each_remote_state_without_secrets() {
    let off = RemoteStatus {
        enabled: false,
        running: false,
        desktop_name: "Neutrafi".to_string(),
        pin: None,
        port: None,
        host: None,
        path: None,
        mdns: false,
        pairing: None,
        pairing_question: None,
        connected_phones: 0,
        connected_device_ids: Vec::new(),
        error: None,
    };
    assert_eq!(phone_verdict(&off, 0).status, "skipped");

    let on = RemoteStatus {
        enabled: true,
        running: true,
        pin: Some("sha256:abcd".to_string()),
        port: Some(8443),
        mdns: true,
        connected_phones: 1,
        connected_device_ids: vec!["dev_a".to_string()],
        ..off.clone()
    };
    let verdict = phone_verdict(&on, 2);
    assert_eq!(verdict.status, "pass");
    assert!(verdict.has_pin);
    let mut phone = check("phone", "pass");
    phone.details = serde_json::to_value(&verdict).expect("details");
    let report = build_report(&[phone], app(), system(), &redactor(), "t".to_string());
    let json = serde_json::to_string(&report).expect("json");
    assert!(!json.contains("sha256:abcd"), "the pin is in {json}");
    assert_eq!(report.checks[0].details["hasPin"], json!(true));
    assert_eq!(verdict.connected_phones, 1);
    assert!(verdict.summary.contains("port 8443"));
    assert!(verdict.summary.contains("1 phone is connected"));
    assert!(!verdict.summary.contains("10 minutes"));
    assert!(!verdict.summary.to_lowercase().contains("token"));

    let idle = RemoteStatus {
        connected_phones: 0,
        connected_device_ids: Vec::new(),
        ..on.clone()
    };
    let verdict = phone_verdict(&idle, 2);
    assert_eq!(verdict.status, "pass");
    assert!(verdict
        .summary
        .contains("No paired phone is connected right now."));

    let no_pin = RemoteStatus { pin: None, ..on };
    assert_eq!(phone_verdict(&no_pin, 0).status, "fail");
}

#[test]
fn report_path_suggestion_is_absolute_and_dated() {
    let suggestion = diagnostics_report_path();
    assert!(Path::new(&suggestion.path).is_absolute());
    assert!(suggestion.path.contains("Neutrafi-report-"));
    assert!(suggestion.path.ends_with(".zip"));
}
