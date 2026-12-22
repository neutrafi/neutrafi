use super::*;
use nf_live::{Route, RouteMode};

fn state(settings: &mut DeviceSettings, devices: Vec<AudioDevice>) -> OutputsState {
    let temp = TempDir::new();
    build_outputs_state(
        &service_with(devices, Vec::new()),
        settings,
        &profiles(&temp),
        &crate::config::OutputsConfig::default(),
    )
    .expect("state")
}

fn of(settings: &mut DeviceSettings, devices: Vec<AudioDevice>) -> BTreeMap<String, Route> {
    super::super::routes_in_use::of(&state(settings, devices))
}

#[test]
fn every_part_of_a_saved_route_reaches_the_live_chain() {
    let modes = [
        ("stereo", RouteMode::Stereo),
        ("swap", RouteMode::Swap),
        ("mono", RouteMode::Mono),
        ("left", RouteMode::Left),
        ("right", RouteMode::Right),
    ];
    for (saved, mode) in modes {
        let mut settings = DeviceSettings::default();
        settings.routes.push(StoredRoute {
            mode: saved.to_string(),
            trim_db: -4.5,
            balance: 20,
            ..route("r", "dev-a", 3, 4)
        });
        let expected = Route {
            channels: [2, 3],
            mode,
            trim_db: -4.5,
            balance: 20,
        };
        assert_eq!(
            of(&mut settings, vec![interface("dev-a", 4)]),
            BTreeMap::from([("dev-a".to_string(), expected)]),
            "{saved}"
        );
    }
}

#[test]
fn every_output_has_the_route_it_plays_with() {
    let mut settings = DeviceSettings {
        routes: vec![
            route("a-front", "dev-a", 1, 2),
            route("a-rear", "dev-a", 3, 4),
            route("b-rear", "dev-b", 3, 4),
            route("b-front", "dev-b", 1, 2),
            route("gone-rear", "dev-gone", 5, 6),
            route("gone-front", "dev-gone", 1, 2),
        ],
        active_route_id: Some("a-rear".to_string()),
        ..DeviceSettings::default()
    };
    let channels = |routes: BTreeMap<String, Route>| {
        ["dev-a", "dev-b", "dev-gone"].map(|uid| routes[uid].channels)
    };
    let mut in_use = interface("dev-a", 4);
    in_use.is_default_output = true;
    assert_eq!(
        channels(of(&mut settings, vec![in_use, interface("dev-b", 2)])),
        [
            [2, 3], // the active one
            [0, 1], // the first one this device can play
            [4, 5], // the first one, for the return of the device
        ]
    );
}

#[test]
fn the_user_hears_of_it_once_when_the_channels_of_the_route_in_use_are_gone() {
    let notice = |settings: &mut DeviceSettings, in_use: &str, dac_channels: u32| {
        let devices = [("DAC", dac_channels), ("Headphones", 2)].map(|(uid, channels)| {
            let mut device = interface(uid, channels);
            device.is_default_output = uid == in_use;
            device
        });
        let before = settings.active_route_id.clone();
        let state = state(settings, devices.into());
        super::super::routes_in_use::lost_channels(before.as_deref(), &state)
    };
    let settings = |routes: &[StoredRoute]| DeviceSettings {
        routes: routes.to_vec(),
        active_route_id: Some("Rear".to_string()),
        ..DeviceSettings::default()
    };
    let (front, rear) = (route("Front", "DAC", 1, 2), route("Rear", "DAC", 3, 4));

    let mut both = settings(&[front, rear.clone()]);
    assert_eq!(notice(&mut both, "DAC", 4), None, "all channels are there");
    assert_eq!(
        notice(&mut both, "DAC", 2).as_deref(),
        Some("DAC has 2 channels now, so Rear cannot play. Now playing through Front.")
    );
    assert_eq!(notice(&mut both, "DAC", 2), None, "said once");

    let mut only = settings(&[rear]);
    assert_eq!(
        notice(&mut only.clone(), "Headphones", 2),
        None,
        "it does not play now"
    );
    assert_eq!(
        notice(&mut only.clone(), "DAC", 1),
        None,
        "one channel, as in a call"
    );
    assert_eq!(
        notice(&mut only, "DAC", 2).as_deref(),
        Some("DAC has 2 channels now, so Rear cannot play. Now playing through channels 1 and 2.")
    );
    assert_eq!(notice(&mut only, "DAC", 2), None, "said once");
}
