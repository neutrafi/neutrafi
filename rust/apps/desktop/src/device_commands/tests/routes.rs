use super::*;

fn ids<'a>(values: &'a [&str]) -> impl Iterator<Item = String> + 'a {
    values.iter().map(|value| (*value).to_string())
}

#[test]
fn route_ids_are_slugged_and_never_empty() {
    let cases = [
        ("Dock & Speakers!", "route-dock-speakers"),
        ("  --  ", "route-item"),
        ("", "route-item"),
        ("ÄÖÜ", "route-item"),
        ("USB-C", "route-usb-c"),
    ];
    for (base, expected) in cases {
        assert_eq!(
            unique_id("route", base, std::iter::empty()),
            expected,
            "{base:?}"
        );
    }
    let long = "a".repeat(100);
    let id = unique_id("route", &long, std::iter::empty());
    assert_eq!(id.len(), "route-".len() + 40);
}

#[test]
fn route_ids_skip_taken_suffixes() {
    assert_eq!(
        unique_id("route", "main", ids(&["route-main"])),
        "route-main-2"
    );
    assert_eq!(
        unique_id("route", "main", ids(&["route-main", "route-main-2"])),
        "route-main-3"
    );
    assert_eq!(
        unique_id("route", "main", ids(&["route-other"])),
        "route-main"
    );
}

#[test]
fn a_route_is_unavailable_when_its_output_cannot_carry_it() {
    let mut dead = sample_output("dev-dead", "Dead");
    dead.alive = false;
    let mut mono = sample_output("dev-mono", "Mono");
    mono.output_channels = 1;
    let devices = vec![sample_output("dev-a", "Main"), dead, mono];
    let cases = [
        ("missing device", route("r", "dev-missing", 1, 2), true),
        ("device not alive", route("r", "dev-dead", 1, 2), true),
        ("one channel only", route("r", "dev-mono", 1, 2), true),
        ("left channel zero", route("r", "dev-a", 0, 2), true),
        (
            "right past the last channel",
            route("r", "dev-a", 1, 3),
            true,
        ),
        ("same channel twice", route("r", "dev-a", 2, 2), true),
        ("stereo pair", route("r", "dev-a", 1, 2), false),
        ("swapped pair", route("r", "dev-a", 2, 1), false),
    ];
    for (label, candidate, expected) in cases {
        assert_eq!(route_unavailable(&candidate, &devices), expected, "{label}");
    }
}

#[test]
fn a_route_that_cannot_play_says_what_is_missing() {
    let service = service_with(vec![interface("Studio DAC", 2)], Vec::new());
    let mut settings = DeviceSettings {
        routes: vec![
            route("Rear", "Studio DAC", 3, 4),
            route("Desk", "Unplugged", 1, 2),
        ],
        ..DeviceSettings::default()
    };
    let mut refused = |id: &str| apply_route_id(&service, &mut settings, id).expect_err(id);
    let (rear, desk) = (refused("Rear"), refused("Desk"));
    assert_eq!(rear.code, "outputs.route_unavailable");
    assert_eq!(
        rear.message,
        "Rear cannot play: it needs channels 3 and 4, and Studio DAC has 2. Rebind this route first."
    );
    assert_eq!(
        desk.message,
        "Desk cannot play: its device is not connected. Rebind this route first."
    );
}

#[test]
fn the_default_route_is_the_first_usable_one_for_that_output() {
    let mut dead = sample_output("dev-dead", "Dead");
    dead.alive = false;
    let devices = vec![sample_output("dev-a", "Main"), dead];
    let routes = vec![
        route("r-broken", "dev-a", 3, 3),
        route("r-good", "dev-a", 1, 2),
        route("r-other", "dev-b", 1, 2),
    ];
    assert_eq!(
        default_route_for(&routes, &devices, "dev-a").map(|r| r.id.as_str()),
        Some("r-good")
    );
    assert!(default_route_for(&routes, &devices, "dev-dead").is_none());
    assert_eq!(
        route_with_id(&routes, "r-other").map(|r| r.device_id.as_str()),
        Some("dev-b")
    );
    assert!(route_with_id(&routes, "r-none").is_none());
}

#[test]
fn seeding_adds_one_stereo_route_per_live_stereo_output() {
    let mut dead = sample_output("dev-dead", "Dead");
    dead.alive = false;
    let mut mono = sample_output("dev-mono", "Mono");
    mono.output_channels = 1;
    let mut mic = sample_output("dev-mic", "Mic");
    mic.output_channels = 0;
    mic.input_channels = 2;
    let devices = vec![sample_output("dev-a", "Main"), dead, mono, mic];
    let mut settings = DeviceSettings::default();
    seed_routes(&mut settings, &devices);
    assert_eq!(settings.routes.len(), 1);
    assert_eq!(settings.routes[0].device_id, "dev-a");
    assert_eq!(settings.routes[0].name, "Main 1-2");
    assert_eq!(
        (
            settings.routes[0].left_channel,
            settings.routes[0].right_channel
        ),
        (1, 2)
    );

    // Seeding never touches routes the user already has.
    seed_routes(&mut settings, &[sample_output("dev-b", "Other")]);
    assert_eq!(settings.routes.len(), 1);
    assert_eq!(settings.routes[0].device_id, "dev-a");
}

#[test]
fn seeding_one_route_reuses_an_existing_route_for_the_device() {
    let mut settings = DeviceSettings::default();
    let main = sample_output("dev-a", "Main");
    seed_route_for_device(&mut settings, &main);
    seed_route_for_device(&mut settings, &main);
    assert_eq!(settings.routes.len(), 1);
    assert_eq!(settings.routes[0].name, "Main 1-2");
}

#[test]
fn an_output_with_one_channel_can_be_chosen_and_plays_without_a_route() {
    let service = service_with(
        vec![interface("speakers", 2), interface("headset", 1)],
        Vec::new(),
    );
    let mut settings = DeviceSettings::default();
    for (output, route) in [
        ("speakers", Some("route-speakers")),
        ("headset", None),
        ("speakers", Some("route-speakers")),
    ] {
        select_output_in_change(&service, &mut settings, output).expect(output);
        assert_eq!(settings.active_route_id.as_deref(), route, "{output}");
        let playing = service.backend().default_output_uid().expect("output");
        assert_eq!(playing.as_deref(), Some(output));
    }
    assert_eq!(settings.routes.len(), 1);
}

#[test]
fn deleting_the_route_in_use_leaves_the_sound_on_its_device() {
    let service = service_with(
        vec![interface("dev-speakers", 2), interface("dev-phones", 4)],
        Vec::new(),
    );
    let backend = service.backend();
    backend.set_default_output("dev-phones").expect("output");
    let mut settings = DeviceSettings {
        routes: vec![
            route("speakers", "dev-speakers", 1, 2),
            route("front", "dev-phones", 1, 2),
            route("rear", "dev-phones", 3, 4),
        ],
        active_route_id: Some("rear".to_string()),
        ..DeviceSettings::default()
    };
    // The next route of the device, and channels 1-2 when it has none left.
    for (deleted, now) in [("rear", Some("front")), ("front", None)] {
        remove_route(&mut settings, deleted).expect(deleted);
        let config = crate::config::OutputsConfig::default();
        let state = build_outputs_state(&service, &mut settings, &config).expect("state");
        assert_eq!(state.active_output_id.as_deref(), Some("dev-phones"));
        assert_eq!(state.active_route_id.as_deref(), now);
        let output = backend.default_output_uid().expect("output");
        assert_eq!(output.as_deref(), Some("dev-phones"));
    }
    let error = remove_route(&mut settings, "speakers").expect_err("last");
    assert_eq!(error.code, "outputs.last_route");
}
