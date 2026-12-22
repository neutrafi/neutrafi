use super::super::plain::*;
use super::super::Action;
use serde_json::{json, Value};

#[test]
fn plain_action_change_picks_the_formatter_for_each_action_family() {
    let output = json!({"output": {"name": "Speakers", "id": "s1"}});
    for action in [
        Action::OutputNext,
        Action::OutputPrevious,
        Action::OutputSwitchAb,
    ] {
        assert_eq!(
            plain_action_change(&action, &output).unwrap(),
            vec!["Output: Speakers (s1)"]
        );
    }
    let volume = json!({"level": 0.2});
    assert_eq!(
        plain_action_change(&Action::VolumeUp { step: None }, &volume).unwrap(),
        vec!["Volume: 20% (unknown)"]
    );
    let muted = json!({"muted": true});
    assert_eq!(
        plain_action_change(&Action::MuteToggle, &muted).unwrap(),
        vec!["Mute: on"]
    );
    let correction = json!({"enabled": false});
    assert_eq!(
        plain_action_change(&Action::CorrectionToggle, &correction).unwrap(),
        vec!["Correction: off"]
    );
    let profile = json!({"profile": {"name": "Night", "id": "p1"}});
    assert_eq!(
        plain_action_change(
            &Action::ProfileUse {
                target: "Night".into()
            },
            &profile
        )
        .unwrap(),
        vec!["Active profile: Night (p1)"]
    );
    assert!(plain_action_change(&Action::WindowShow, &json!({}))
        .unwrap()
        .is_empty());
    assert!(plain_action_change(&Action::AppQuit, &json!({}))
        .unwrap()
        .is_empty());
}

#[test]
fn app_actions_name_the_app_or_fall_back_to_the_target() {
    let app = json!({"app": {"name": "Spotify", "id": "sp", "level": 50, "muted": true}});
    let volume = Action::AppVolume {
        app: "spotify".into(),
        percent: 50,
    };
    assert_eq!(
        plain_action_change(&volume, &app).unwrap(),
        vec!["Spotify (sp): volume 50%"]
    );
    let mute = Action::AppMuteOn {
        app: "spotify".into(),
    };
    assert_eq!(
        plain_action_change(&mute, &app).unwrap(),
        vec!["Spotify (sp): mute on"]
    );
    // Without an app object the reply only echoes the target the user typed.
    let empty = json!({});
    assert_eq!(
        plain_action_change(&volume, &empty).unwrap(),
        vec!["spotify: volume 50%"]
    );
    assert_eq!(
        plain_action_change(&mute, &empty).unwrap(),
        vec!["spotify: mute changed."]
    );
}

#[test]
fn named_line_handles_objects_missing_fields_and_absent_values() {
    let full = json!({"name": "Speakers", "id": "s1"});
    assert_eq!(
        named_line("Output", Some(&full), "none"),
        "Output: Speakers (s1)"
    );
    let partial = json!({});
    assert_eq!(
        named_line("Output", Some(&partial), "none"),
        "Output: unknown ()"
    );
    let text = json!("Speakers");
    assert_eq!(named_line("Output", Some(&text), "none"), "Output: none");
    assert_eq!(named_line("Output", None, "none"), "Output: none");
}

#[test]
fn volume_line_clamps_rounds_and_marks_mute() {
    let cases = [
        (
            json!({"level": 0.5, "path": "output", "muted": true}),
            "Volume: 50% (output) - muted",
        ),
        (json!({"level": 1.7, "path": "app"}), "Volume: 100% (app)"),
        (json!({"level": -0.4}), "Volume: 0% (unknown)"),
        (
            json!({"level": 0.005, "path": "output"}),
            "Volume: 1% (output)",
        ),
        (json!({}), "Volume: 0% (unknown)"),
    ];
    for (value, expected) in cases {
        assert_eq!(volume_line(&value), expected, "{value}");
    }
}

#[test]
fn plain_status_reports_every_field_of_a_running_engine() {
    let value = json!({
        "version": "1.2.3",
        "output": {"name": "Speakers", "id": "s1"},
        "volume": {"level": 0.5, "path": "output", "muted": false},
        "mute": true,
        "correction": {"enabled": true, "bypassed": true},
        "activeProfile": {"name": "Night", "id": "p1"},
        "engine": {"running": true, "sampleRate": 48000.0, "bufferFrames": 256,
                   "latencyMs": 5.5, "message": "ok"}
    });
    assert_eq!(
        plain_status(&value).unwrap(),
        vec![
            "Neutrafi 1.2.3",
            "Output: Speakers (s1)",
            "Volume: 50% (output)",
            "Mute: on",
            "Correction: on (bypassed)",
            "Active profile: Night (p1)",
            "Engine: running - 48000 Hz, 256 frames - 5.5 ms latency - ok",
        ]
    );
}

#[test]
fn plain_status_marks_a_stopped_engine_and_missing_sections() {
    let stopped = json!({
        "correction": {"enabled": true, "bypassed": false},
        "engine": {"running": false, "sampleRate": 0.0, "bufferFrames": 0,
                   "latencyMs": 0.0, "message": "idle"}
    });
    let lines = plain_status(&stopped).unwrap();
    assert_eq!(lines[0], "Neutrafi unknown");
    assert_eq!(lines[1], "Output: none");
    assert_eq!(lines[3], "Mute: off");
    assert_eq!(lines[4], "Correction: not running");
    assert_eq!(lines[6], "Engine: stopped - 0 Hz, 0 frames - idle");

    let empty = plain_status(&json!({})).unwrap();
    assert_eq!(empty[4], "Correction: off");
    assert_eq!(empty[6], "Engine: unknown");
}

#[test]
fn plain_status_says_what_it_knows_while_the_outputs_cannot_be_read() {
    let waiting = json!({
        "version": "1.2.3",
        "output": null, "volume": null, "mute": null,
        "outputsError": "Not now.",
        "correction": {"enabled": true, "bypassed": false},
        "activeProfile": {"name": "Night", "id": "p1"},
        "engine": {"running": false, "starting": true, "sampleRate": 0.0, "bufferFrames": 0,
                   "latencyMs": 0.0, "message": "Waiting for permission."}
    });
    assert_eq!(
        plain_status(&waiting).unwrap(),
        vec![
            "Neutrafi 1.2.3",
            "Output: unknown - Not now.",
            "Volume: unknown",
            "Mute: unknown",
            "Correction: not running",
            "Active profile: Night (p1)",
            "Engine: starting - Waiting for permission.",
        ]
    );
    let error = crate::cli::run::volume_of(&waiting).expect_err("no volume");
    assert_eq!(error.message, "Not now.");
}

#[test]
fn plain_output_list_marks_the_active_output_and_handles_empty() {
    let value = json!({"outputs": [
        {"active": true, "name": "Speakers", "id": "s1"},
        {"name": "Headphones", "id": "h1"},
        {}
    ]});
    assert_eq!(
        plain_output_list(&value).unwrap(),
        vec!["* Speakers (s1)", "  Headphones (h1)", "  unknown ()",]
    );
    for empty in [json!({"outputs": []}), json!({})] {
        assert_eq!(
            plain_output_list(&empty).unwrap(),
            vec!["No connected outputs."]
        );
    }
}

#[test]
fn plain_correction_and_mute_change_read_their_flags() {
    assert_eq!(
        plain_correction_change(&json!({"enabled": true, "running": true, "bypassed": false}))
            .unwrap(),
        vec!["Correction: on"]
    );
    assert_eq!(
        plain_correction_change(&json!({})).unwrap(),
        vec!["Correction: off"]
    );
    assert_eq!(
        plain_mute_change(&json!({"muted": true})).unwrap(),
        vec!["Mute: on"]
    );
    assert_eq!(plain_mute_change(&json!({})).unwrap(), vec!["Mute: off"]);
    assert_eq!(
        plain_volume_change(&json!({"level": 0.25, "path": "x"})).unwrap(),
        vec!["Volume: 25% (x)"]
    );
    assert_eq!(
        plain_profile_change(&json!({})).unwrap(),
        vec!["Active profile: none"]
    );
}

#[test]
fn plain_profile_list_marks_the_active_profile_and_handles_empty() {
    let value = json!({
        "activeId": "p2",
        "profiles": [
            {"id": "p1", "name": "One", "kind": "eq", "meta": "3 bands"},
            {"id": "p2", "name": "Two", "kind": "room", "meta": ""}
        ]
    });
    assert_eq!(
        plain_profile_list(&value).unwrap(),
        vec!["  One (p1) - eq, 3 bands", "* Two (p2) - room, "]
    );
    assert_eq!(
        plain_profile_list(&json!({"profiles": []})).unwrap(),
        vec!["No profiles."]
    );
}

#[test]
fn plain_app_list_shows_levels_mute_and_the_unavailable_reason() {
    let value: Value = json!({
        "perAppVolume": true,
        "apps": [
            {"id": "sp", "name": "Spotify", "level": 40, "muted": true, "status": "playing"},
            {"level": 3}
        ]
    });
    assert_eq!(
        plain_app_list(&value).unwrap(),
        vec!["Spotify (sp): 40% muted [playing]", "unknown (): 3% []"]
    );

    let unavailable = json!({"perAppVolume": false, "detail": "helper missing", "apps": []});
    assert_eq!(
        plain_app_list(&unavailable).unwrap(),
        vec![
            "No apps configured.",
            "Per-app volume: unavailable - helper missing"
        ]
    );
    let silent = json!({"apps": []});
    assert_eq!(
        plain_app_list(&silent).unwrap(),
        vec!["No apps configured."]
    );
}

#[test]
fn plain_app_change_uses_the_reported_name_and_level() {
    let value = json!({"app": {"name": "Spotify", "id": "sp", "level": 50}});
    assert_eq!(
        plain_app_change(&value, "spotify", Some(50)).unwrap(),
        vec!["Spotify (sp): volume 50%"]
    );
    let mut waiting = value.clone();
    waiting["note"] = json!("Correction is off.");
    assert_eq!(
        plain_app_change(&waiting, "spotify", Some(50)).unwrap(),
        vec!["Spotify (sp): volume 50%", "Correction is off."]
    );
    assert_eq!(
        plain_app_change(&json!({}), "spotify", None).unwrap(),
        vec!["spotify: mute changed."]
    );
}
