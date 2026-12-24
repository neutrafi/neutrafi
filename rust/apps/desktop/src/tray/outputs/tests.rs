use super::*;

fn device(id: &str, name: &str, kind: &str, connected: bool) -> DeviceView {
    DeviceView {
        id: id.to_string(),
        name: name.to_string(),
        kind: kind.to_string(),
        connected,
    }
}

fn route(id: &str, name: &str) -> RouteView {
    RouteView {
        id: id.to_string(),
        name: name.to_string(),
    }
}

fn view(devices: Vec<DeviceView>, routes: Vec<RouteView>) -> OutputsView {
    OutputsView {
        devices,
        routes,
        groups: Vec::new(),
        active_output_id: None,
        active_route_id: None,
        compare_pair: Vec::new(),
    }
}

#[test]
fn the_menu_lists_only_connected_outputs() {
    let outputs = view(
        vec![
            device("out-a", "Desk Speakers", "output", true),
            device("out-gone", "Old Dock", "output", false),
            device("mic", "USB Mic", "input", true),
            device("out-b", "Headphones", "output", true),
        ],
        Vec::new(),
    );
    let mut state = TrayState::default();
    apply_outputs(&mut state, outputs);
    assert!(state.outputs_known);
    assert_eq!(
        state.outputs,
        vec![
            Choice {
                id: "out-a".to_string(),
                name: "Desk Speakers".to_string(),
            },
            Choice {
                id: "out-b".to_string(),
                name: "Headphones".to_string(),
            },
        ]
    );
}

#[test]
fn a_playing_group_is_the_output_in_use() {
    let group = |id: &str, playing| GroupView {
        id: id.to_string(),
        name: format!("Group {id}"),
        playing,
    };
    let mut outputs = view(
        vec![device("out-a", "Desk Speakers", "output", true)],
        Vec::new(),
    );
    outputs.active_output_id = Some("out-a".to_string());
    outputs.groups = vec![group("stopped", false), group("on", true)];
    let mut state = TrayState::default();
    apply_outputs(&mut state, outputs);
    assert_eq!(state.active_output.as_deref(), Some("on"));
    let names: Vec<_> = state.outputs.iter().map(|choice| &choice.name).collect();
    assert_eq!(names, ["Group on", "Desk Speakers"]);
}

#[test]
fn an_empty_device_list_is_known_but_empty() {
    let mut state = TrayState::default();
    apply_outputs(&mut state, view(Vec::new(), Vec::new()));
    assert!(state.outputs_known);
    assert!(state.outputs.is_empty());
    assert_eq!(state.compare_target, None);
}

#[test]
fn the_active_output_is_copied_even_when_it_is_not_listed() {
    let mut outputs = view(Vec::new(), Vec::new());
    outputs.active_output_id = Some("out-x".to_string());
    let mut state = TrayState::default();
    apply_outputs(&mut state, outputs);
    assert_eq!(state.active_output.as_deref(), Some("out-x"));
}

#[test]
fn compare_target_is_the_other_route_of_the_pair() {
    let routes = || vec![route("r-a", "Near"), route("r-b", "Far")];
    let cases = [
        // (active route, expected target name)
        (Some("r-a"), Some("Far")),
        (Some("r-b"), Some("Near")),
        (None, Some("Near")),
        (Some("r-other"), Some("Near")),
    ];
    for (active, expected) in cases {
        let mut outputs = view(Vec::new(), routes());
        outputs.compare_pair = vec!["r-a".to_string(), "r-b".to_string()];
        outputs.active_route_id = active.map(str::to_string);
        let mut state = TrayState::default();
        apply_outputs(&mut state, outputs);
        assert_eq!(
            state.compare_target.as_deref(),
            expected,
            "active {active:?}"
        );
    }
}

#[test]
fn compare_target_needs_a_complete_pair_with_known_routes() {
    let routes = || vec![route("r-a", "Near")];
    let cases: [(Vec<&str>, Option<&str>); 5] = [
        (Vec::new(), None),
        (vec!["r-a"], None),
        (vec!["r-a", "r-a", "r-a"], None),
        // The target of the pair is no longer saved, so there is no item.
        (vec!["r-a", "r-gone"], None),
        // Active is not the first route, so the target is the first, which is not saved.
        (vec!["r-gone", "r-a"], None),
    ];
    for (pair, expected) in cases {
        let mut outputs = view(Vec::new(), routes());
        outputs.compare_pair = pair.iter().map(|id| (*id).to_string()).collect();
        outputs.active_route_id = Some("r-a".to_string());
        let mut state = TrayState::default();
        apply_outputs(&mut state, outputs);
        assert_eq!(state.compare_target.as_deref(), expected, "pair {pair:?}");
    }
}

#[test]
fn outputs_view_reads_the_camel_case_page_json() {
    let json = r#"{
        "devices": [{"id":"out-a","name":"Desk","kind":"output","connected":true,"volume":0.5}],
        "routes": [{"id":"r-a","name":"Near","extra":true}],
        "groups": [{"id":"g-a","name":"Pair","playing":false,"destinations":[]}],
        "activeOutputId": "out-a",
        "activeRouteId": null,
        "comparePair": ["r-a"]
    }"#;
    let parsed: OutputsView = serde_json::from_str(json).expect("page json");
    assert_eq!(parsed.devices.len(), 1);
    assert!(parsed.devices[0].connected);
    assert_eq!(parsed.active_output_id.as_deref(), Some("out-a"));
    assert_eq!(parsed.active_route_id, None);
    assert_eq!(parsed.compare_pair, vec!["r-a".to_string()]);
    assert!(serde_json::from_str::<OutputsView>(r#"{"devices":[]}"#).is_err());
}

#[test]
fn mute_is_off_when_nothing_can_apply_it() {
    use crate::correction_commands::CorrectionControl;
    use nf_devices::{sample_output, DeviceMute, FakeBackend};

    let software = std::sync::Mutex::new(CorrectionControl::default());
    let mute = |backend: &FakeBackend, processing| {
        mute_of(&crate::volume_control::current(
            backend, &software, processing,
        ))
    };
    let mut plain = sample_output("hdmi", "Monitor");
    plain.is_default_output = true;
    plain.mute = None;
    let mut own_mute = plain.clone();
    own_mute.mute = Some(DeviceMute {
        muted: true,
        writable: true,
    });
    let plain = FakeBackend::with_devices(vec![plain]);

    assert_eq!(mute(&plain, false), Mute::Unavailable);
    assert_eq!(mute(&plain, true), Mute::Available { muted: false });
    let own_mute = FakeBackend::with_devices(vec![own_mute]);
    assert_eq!(mute(&own_mute, false), Mute::Available { muted: true });
    assert_eq!(mute(&FakeBackend::default(), false), Mute::Unavailable);
}

#[test]
fn a_menu_click_gets_the_lock_while_the_menu_is_built() {
    let last = Mutex::new(None);
    let build = |bypassed: bool, result: fn() -> tauri::Result<()>| {
        let mut built = false;
        let state = TrayState {
            bypassed,
            ..TrayState::default()
        };
        let shown = show_new(&last, state, |_| {
            built = true;
            // A click on the main thread takes this lock, and the menu waits for that thread.
            assert!(last.try_lock().is_ok(), "locked while the menu is built");
            result()
        });
        (built, shown.is_ok())
    };
    assert_eq!(build(false, || Ok(())), (true, true));
    assert_eq!(build(false, || Ok(())), (false, true), "nothing new");
    let failed = || Err(tauri::Error::FailedToReceiveMessage);
    assert_eq!(build(true, failed), (true, false));
    assert_eq!(build(true, || Ok(())), (true, true), "tried again");
}
