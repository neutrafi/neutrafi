use super::*;

fn all_actions() -> Vec<Action> {
    vec![
        Action::OutputSet {
            target: "usb".to_string(),
        },
        Action::OutputNext,
        Action::OutputPrevious,
        Action::OutputSwitchPair,
        Action::VolumeSet { percent: 40 },
        Action::VolumeUp { step: Some(5) },
        Action::VolumeDown { step: None },
        Action::MuteOn,
        Action::MuteOff,
        Action::MuteToggle,
        Action::NeutrafiOn,
        Action::NeutrafiOff,
        Action::NeutrafiToggle,
        Action::ProfileUse {
            target: "flat".to_string(),
        },
        Action::AppVolume {
            app: "com.spotify.client".to_string(),
            percent: 30,
        },
        Action::AppMuteOn {
            app: "com.spotify.client".to_string(),
        },
        Action::AppMuteOff {
            app: "com.spotify.client".to_string(),
        },
        Action::AppMuteToggle {
            app: "com.spotify.client".to_string(),
        },
        Action::WindowShow,
        Action::AppQuit,
    ]
}

#[test]
fn action_ids_match_serialized_names() {
    let mut ids = std::collections::HashSet::new();
    for action in all_actions() {
        let value = serde_json::to_value(&action).expect("serialize");
        assert_eq!(value["name"], action.id(), "{action:?}");
        assert!(ids.insert(action.id().to_string()), "duplicate id");
        let parsed: Action = serde_json::from_value(value).expect("deserialize");
        assert_eq!(parsed, action);
        action.validate().expect("valid action");
    }
}

#[test]
fn action_validation_rejects_bad_parameters() {
    assert!(Action::OutputSet {
        target: "  ".to_string()
    }
    .validate()
    .is_err());
    assert!(Action::ProfileUse {
        target: "x".repeat(MAX_NAME_BYTES + 1)
    }
    .validate()
    .is_err());
    assert!(Action::VolumeSet { percent: 101 }.validate().is_err());
    assert!(Action::VolumeUp { step: Some(0) }.validate().is_err());
    assert!(Action::VolumeDown { step: Some(101) }.validate().is_err());
    assert!(Action::AppVolume {
        app: "x".to_string(),
        percent: 201
    }
    .validate()
    .is_err());
    assert!(Action::AppVolume {
        app: "x".to_string(),
        percent: 150
    }
    .validate()
    .is_ok());
    assert!(Action::AppMuteOn { app: String::new() }.validate().is_err());
    assert!(Action::VolumeUp { step: Some(1) }.validate().is_ok());
    assert!(Action::AppMuteToggle {
        app: "com.example.app".to_string()
    }
    .validate()
    .is_ok());
}

#[test]
fn query_ids_match_wire_names() {
    for query in [
        Query::Status,
        Query::OutputList,
        Query::ProfileList,
        Query::AppList,
    ] {
        let value = serde_json::to_value(query).expect("serialize");
        assert_eq!(value, query.id());
        let parsed: Query = serde_json::from_value(value).expect("deserialize");
        assert_eq!(parsed, query);
    }
}

#[test]
fn only_the_window_and_quit_work_without_a_device() {
    let free: Vec<_> = all_actions()
        .into_iter()
        .filter(|action| !action.needs_devices())
        .collect();
    assert_eq!(free, [Action::WindowShow, Action::AppQuit]);
}

#[test]
fn a_status_without_the_outputs_still_says_the_rest() {
    let report = |outputs| {
        serde_json::to_value(StatusReport {
            version: "1.0".to_string(),
            outputs,
            neutrafi: SwitchReport {
                enabled: true,
                bypassed: false,
                status: "Not running".to_string(),
            },
            active_profile: None,
            engine: crate::audio_status_for(&AppState::default()).unwrap(),
        })
        .unwrap()
    };
    let unread = report(OutputsStatus::unknown("Not now."));
    assert_eq!(unread["outputsError"], "Not now.");
    assert!(unread["output"].is_null() && unread["volume"].is_null() && unread["mute"].is_null());
    assert_eq!(unread["neutrafi"]["enabled"], true);
    assert_eq!(unread["engine"]["running"], false);

    let read = report(OutputsStatus::new(
        Some(("dac".to_string(), "Desk DAC".to_string())),
        volume_control::VolumeChange {
            level: 0.425,
            muted: true,
            path: "usb".to_string(),
            device_name: None,
            device_id: None,
            adjustable: true,
            mutable: true,
            level_unknown: false,
        },
    ));
    assert_eq!(read["output"], json!({"id": "dac", "name": "Desk DAC"}));
    assert_eq!(read["volume"]["percent"], 43);
    assert_eq!(read["mute"], true);
    assert!(read["outputsError"].is_null());
}

#[test]
fn a_sound_system_that_is_away_is_said_in_plain_words() {
    let away = nf_devices::DeviceError::Io("`pactl`: Connection failure".to_string());
    let plain = unreadable("outputs", away.into());
    assert_eq!(
        plain.message,
        "The outputs cannot be read now. Try again in a moment."
    );
    let missing = nf_devices::DeviceError::Unsupported("Install `pulseaudio-utils`.".to_string());
    assert_eq!(
        unreadable("outputs", missing.into()).message,
        "Install `pulseaudio-utils`."
    );
}
