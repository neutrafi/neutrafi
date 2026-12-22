use super::*;

#[test]
fn every_transport_has_its_ui_label() {
    let cases = [
        (Transport::BuiltIn, "builtin"),
        (Transport::Usb, "usb"),
        (Transport::Bluetooth, "bluetooth"),
        (Transport::Virtual, "virtual"),
        (Transport::Aggregate, "aggregate"),
        (Transport::Hdmi, "hdmi"),
        (Transport::DisplayPort, "displayPort"),
        (Transport::AirPlay, "airPlay"),
        (Transport::Thunderbolt, "thunderbolt"),
        (Transport::FireWire, "firewire"),
        (Transport::Pci, "pci"),
        (Transport::Unknown, "unknown"),
    ];
    for (transport, label) in cases {
        assert_eq!(transport_label(transport), label, "{transport:?}");
    }
}

#[test]
fn app_colours_repeat_every_palette_length() {
    for index in 0..14 {
        assert_eq!(app_color(index), app_color(index + 7));
    }
    assert_ne!(app_color(0), app_color(1));
    assert_eq!(app_color(usize::MAX).len(), 7);
}

#[test]
fn connected_outputs_skip_inputs_and_unplugged_devices() {
    let mut unplugged = sample_output("dev-gone", "Unplugged");
    unplugged.alive = false;
    let mut mic = sample_output("dev-mic", "Mic");
    mic.kind = nf_devices::DeviceKind::Input;
    mic.output_channels = 0;
    mic.input_channels = 2;
    let service = service_with(
        vec![sample_output("dev-a", "Main Output"), unplugged, mic],
        Vec::new(),
    );
    let mut settings = DeviceSettings::default();
    let state = build_outputs_state(
        &service,
        &mut settings,
        &crate::config::OutputsConfig::default(),
    )
    .expect("state");
    assert_eq!(
        state.connected_outputs(),
        vec![("dev-a".to_string(), "Main Output".to_string())]
    );
}

#[test]
fn active_output_moves_off_an_unplugged_default() {
    let mut unplugged = sample_output("dev-gone", "Unplugged");
    unplugged.is_default_output = true;
    unplugged.alive = false;
    let service = service_with(
        vec![unplugged, sample_output("dev-a", "Main Output")],
        Vec::new(),
    );
    let mut settings = DeviceSettings::default();
    let state = build_outputs_state(
        &service,
        &mut settings,
        &crate::config::OutputsConfig::default(),
    )
    .expect("state");
    assert_eq!(
        state.active_output(),
        Some(("dev-a".to_string(), "Main Output".to_string()))
    );
}

#[test]
fn a_running_group_is_the_output_that_plays() {
    let service = service_with(vec![sample_output("dev-a", "Main Output")], Vec::new());
    let mut settings = DeviceSettings::default();
    let mut state = build_outputs_state(
        &service,
        &mut settings,
        &crate::config::OutputsConfig::default(),
    )
    .expect("state");
    assert_eq!(state.playing_output(), state.active_output());
    let group = |id: &str, name: &str, playing| UiGroup {
        id: id.to_string(),
        name: name.to_string(),
        sample_rate: 48_000.0,
        destinations: Vec::new(),
        playing,
        error: None,
        notice: None,
    };
    state.groups = vec![group("g1", "Desk", false), group("g2", "House", true)];
    assert_eq!(
        state.playing_output(),
        Some(("g2".to_string(), "House".to_string()))
    );
    let listed: Vec<_> = state
        .connected_outputs()
        .into_iter()
        .map(|(id, _)| id)
        .collect();
    assert_eq!(listed, ["g2", "dev-a"]);
}

#[test]
fn active_output_is_none_without_any_output() {
    let service = service_with(Vec::new(), Vec::new());
    let mut settings = DeviceSettings::default();
    let state = build_outputs_state(
        &service,
        &mut settings,
        &crate::config::OutputsConfig::default(),
    )
    .expect("state");
    assert_eq!(state.active_output(), None);
    assert!(state.connected_outputs().is_empty());
}

#[test]
fn app_rows_split_listed_from_hidden_and_report_capability() {
    let service = per_app_service(vec![sample_process("com.tidal.app", "TIDAL", 11)]);
    let mut settings = AppsSettings::default();
    settings.apps.push(spotify_level(40));
    let apps_config = crate::config::AppsConfig {
        hidden_apps: vec![crate::config::ExcludedApp {
            name: "Hidden Player".to_string(),
            identifier: "com.hidden.app".to_string(),
        }],
        ..crate::config::AppsConfig::default()
    };
    let state = build_apps_state(&service, &settings, &apps_config).expect("apps state");
    let listed: Vec<String> = state.saved_apps().into_iter().map(|row| row.0).collect();
    assert!(listed.contains(&"com.spotify.client".to_string()));
    assert!(!listed.contains(&"com.hidden.app".to_string()));
    let hidden = state.hidden_apps();
    assert_eq!(hidden.len(), 1);
    assert_eq!(hidden[0].0, "com.hidden.app");
    assert_eq!(hidden[0].1, "Hidden Player");
    let (per_app_volume, per_app_mute, detail) = state.capability_summary();
    assert_eq!(per_app_volume, state.capabilities.per_app_volume);
    assert_eq!(per_app_mute, state.capabilities.per_app_mute);
    assert_eq!(detail, state.capabilities.detail);
}
