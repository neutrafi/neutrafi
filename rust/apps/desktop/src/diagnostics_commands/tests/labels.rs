use super::*;
use crate::dropout_counters::{DropoutCount, DropoutStatus};

fn check_row(status: &str) -> CheckInput {
    CheckInput {
        id: "row".to_string(),
        title: "Row".to_string(),
        status: status.to_string(),
        summary: "Summary".to_string(),
        answer: None,
        details: serde_json::Value::Null,
    }
}

fn report_with(checks: &[CheckInput], dropouts: DropoutStatus) -> Report {
    let mut report = build_report(
        checks,
        AppInfo {
            name: "Neutrafi".to_string(),
            version: "0.1.0".to_string(),
        },
        SystemInfo {
            platform: "Linux".to_string(),
            os_version: "Test".to_string(),
            arch: "x86_64".to_string(),
        },
        &Redactor::new(None, None),
        "2026-12-19T10:00:00Z".to_string(),
    );
    report.dropouts = dropouts;
    report
}

#[test]
fn markdown_states_the_dropout_counts_or_why_they_are_missing() {
    let counted = DropoutStatus {
        available: true,
        launched_at: "2026-12-19T09:00:00Z".to_string(),
        counts: Some(DropoutCount {
            overloads: Some(3),
            underruns: 1,
            panics: 0,
        }),
    };
    let markdown = render_markdown(&report_with(&[], counted));
    assert!(
        markdown.contains("- Audio dropouts since launch: 3 overloads, 1 underruns, 0 panics"),
        "{markdown}"
    );

    let missing = DropoutStatus {
        available: false,
        launched_at: "2026-12-19T09:00:00Z".to_string(),
        counts: None,
    };
    let markdown = render_markdown(&report_with(&[], missing));
    assert!(markdown.contains("- Audio dropouts since launch: not available on this platform"));
}

#[test]
fn every_check_status_has_its_report_label() {
    let rows = [
        ("pass", "## Row - PASS"),
        ("fail", "## Row - FAIL"),
        ("skipped", "## Row - SKIPPED"),
        ("notRun", "## Row - NOT RUN"),
        ("something-new", "## Row - NOT RUN"),
    ];
    for (status, heading) in rows {
        let report = report_with(
            &[check_row(status)],
            DropoutStatus {
                available: false,
                launched_at: String::new(),
                counts: None,
            },
        );
        let markdown = render_markdown(&report);
        assert!(markdown.contains(heading), "status {status}: {markdown}");
    }
}

#[test]
fn a_phone_link_without_a_known_port_still_passes_with_unknown_port() {
    let status = RemoteStatus {
        enabled: true,
        running: true,
        desktop_name: "Neutrafi".to_string(),
        pin: Some("sha256:abcd".to_string()),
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
    let verdict = phone_verdict(&status, 0);
    assert_eq!(verdict.status, "pass");
    assert!(
        verdict.summary.contains("port unknown"),
        "{}",
        verdict.summary
    );
    assert!(verdict.port.is_none());
}

#[test]
fn system_info_reports_this_architecture_and_a_non_empty_version() {
    let info = system_info();
    assert_eq!(info.arch, std::env::consts::ARCH);
    assert!(!info.os_version.is_empty());
    if cfg!(target_os = "linux") {
        assert_eq!(info.platform, "Linux");
    }
}

#[test]
fn stopping_audio_when_nothing_plays_is_a_no_op() {
    assert!(!diagnostics_stop_audio());
}

#[test]
fn hardware_check_runs_its_sweep_and_holds_one_run_at_a_time() {
    let spec = super::sweep::check_sweep_spec();
    assert_eq!(spec.start_hz, 20.0);
    assert_eq!(spec.end_hz, 20_000.0);
    assert_eq!(spec.sample_rate, 48_000);
    let first = super::sweep_run::RunGuard::begin().expect("first run");
    assert!(super::sweep_run::RunGuard::begin().is_err());
    drop(first);
    assert!(super::sweep_run::RunGuard::begin().is_ok());
}
