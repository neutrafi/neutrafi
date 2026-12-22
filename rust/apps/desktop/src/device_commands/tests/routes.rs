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
    let mut refused =
        |id: &str| apply_route_id(&service, &mut settings, id, &|_| {}).expect_err(id);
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
fn an_output_plays_with_its_last_route_or_the_first_it_can_play() {
    let mut settings = DeviceSettings {
        routes: vec![
            route("rear", "dev-a", 3, 4),
            route("front", "dev-a", 1, 2),
            route("swapped", "dev-a", 2, 1),
            route("other", "dev-b", 1, 2),
        ],
        ..DeviceSettings::default()
    };
    let of = |settings: &DeviceSettings, channels: u32| {
        let devices = [interface("dev-a", channels)];
        route_of_output(settings, &devices, "dev-a").map(|route| route.id.clone())
    };
    assert_eq!(of(&settings, 4).as_deref(), Some("rear"));
    assert_eq!(of(&settings, 2).as_deref(), Some("front"));
    assert_eq!(of(&settings, 1), None);
    // A route of another device, or one that is gone, does not count.
    for (last, plays) in [("swapped", "swapped"), ("other", "rear"), ("gone", "rear")] {
        let last = BTreeMap::from([("dev-a".to_string(), last.to_string())]);
        settings.last_routes = last;
        assert_eq!(of(&settings, 4).as_deref(), Some(plays));
    }
    // One that is not connected keeps its last route, also one with more channels.
    settings.last_routes = BTreeMap::from([("dev-a".to_string(), "rear".to_string())]);
    let away = route_of_output(&settings, &[], "dev-a").map(|route| route.id.as_str());
    assert_eq!(away, Some("rear"));
}

/// An interface with two routes and headphones, as the app sees them.
struct Desk {
    service: DeviceService,
    settings: DeviceSettings,
}

impl Desk {
    fn new() -> Self {
        let mut desk = Self {
            service: service_with(vec![interface("dac", 4), interface("phones", 2)], vec![]),
            settings: DeviceSettings {
                routes: vec![
                    route("front", "dac", 1, 2),
                    route("rear", "dac", 3, 4),
                    route("phones", "phones", 1, 2),
                ],
                ..DeviceSettings::default()
            },
        };
        desk.system_plays("dac");
        desk
    }

    /// Any change ends with this, and so does every device event.
    fn active(&mut self) -> Option<String> {
        let playing = self.service.backend().default_output_uid().expect("output");
        if let Some(uid) = playing {
            follow_output_in_use(&mut self.settings, &uid);
        }
        let config = crate::config::OutputsConfig::default();
        let state = build_outputs_state(&self.service, &mut self.settings, &config);
        state.expect("state").active_route_id
    }

    fn system_plays(&mut self, output: &str) -> Option<String> {
        let backend = self.service.backend();
        backend.set_default_output(output).expect("system");
        self.active()
    }

    fn select(&mut self, output: &str) -> Option<String> {
        select_output_in_change(&self.service, &mut self.settings, output, &|_| {})
            .expect("select");
        self.active()
    }

    fn take(&mut self, route: &str) -> Option<String> {
        apply_route_id(&self.service, &mut self.settings, route, &|_| {}).expect("route");
        self.active()
    }
}

#[test]
fn an_output_comes_back_with_its_last_used_route() {
    let mut desk = Desk::new();
    assert_eq!(desk.active().as_deref(), Some("front"), "nothing chosen");
    desk.take("rear");
    // Chosen in Neutrafi, by a fallback, or in the system's own sound menu.
    for leave in [Desk::select, Desk::system_plays] {
        for come_back in [Desk::select, Desk::system_plays] {
            assert_eq!(leave(&mut desk, "phones").as_deref(), Some("phones"));
            assert_eq!(come_back(&mut desk, "dac").as_deref(), Some("rear"));
        }
    }
    // A restart, while the other output plays.
    desk.system_plays("phones");
    let saved = serde_json::to_string(&desk.settings).expect("json");
    desk.settings = serde_json::from_str(&saved).expect("settings");
    assert_eq!(desk.system_plays("dac").as_deref(), Some("rear"));
    // Another one is the last one now.
    desk.take("front");
    desk.select("phones");
    assert_eq!(desk.select("dac").as_deref(), Some("front"));
}

#[test]
fn an_output_has_its_route_before_the_sound_moves_there() {
    let Desk {
        service,
        mut settings,
    } = Desk::new();
    let handed = std::cell::RefCell::new(Vec::new());
    let first = |routes: BTreeMap<String, nf_live::Route>| {
        let playing = service.backend().default_output_uid().expect("output");
        let step = (playing.expect("one plays"), routes["dac"].channels);
        handed.borrow_mut().push(step);
    };
    let phones = || service.backend().set_default_output("phones");
    phones().expect("system");
    apply_route_id(&service, &mut settings, "rear", &first).expect("route");
    phones().expect("system");
    select_output_in_change(&service, &mut settings, "dac", &first).expect("select");
    let before_the_move = ("phones".to_string(), [2, 3]);
    assert_eq!(handed.take(), [before_the_move.clone(), before_the_move]);

    // The output that plays takes its new route after the change, with a fade.
    apply_route_id(&service, &mut settings, "front", &first).expect("route");
    assert_eq!(handed.take(), []);
}

#[test]
fn a_deleted_or_moved_route_is_the_last_one_of_no_output() {
    let mut desk = Desk::new();
    desk.take("rear");
    desk.select("phones");
    // Deleted while the other output plays, and a new one gets its id.
    remove_route(&mut desk.settings, "rear").expect("delete");
    desk.active();
    desk.settings.routes.push(route("rear", "dac", 3, 4));
    assert_eq!(desk.select("dac").as_deref(), Some("front"));

    desk.take("rear");
    desk.select("phones");
    // Moved to the headphones, which keep the route they were used with.
    let moved = &mut desk.settings.routes[2];
    (moved.device_id, moved.left_channel, moved.right_channel) = ("phones".to_string(), 1, 2);
    assert_eq!(desk.active().as_deref(), Some("phones"));
    assert_eq!(desk.select("dac").as_deref(), Some("front"));
}

#[test]
fn a_route_comes_back_with_its_channels() {
    let mut settings = Desk::new().settings;
    settings.active_route_id = Some("rear".to_string());
    settings.last_routes = BTreeMap::from([("dac".to_string(), "rear".to_string())]);
    let mut active = |channels: u32| {
        let service = service_with(vec![interface("dac", channels)], vec![]);
        let config = crate::config::OutputsConfig::default();
        let state = build_outputs_state(&service, &mut settings, &config).expect("state");
        state.active_route_id
    };
    for (channels, plays) in [
        (4, Some("rear")),
        (2, Some("front")),
        (2, Some("front")),
        (1, None),
        (4, Some("rear")),
    ] {
        assert_eq!(active(channels).as_deref(), plays, "{channels} channels");
    }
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
        select_output_in_change(&service, &mut settings, output, &|_| {}).expect(output);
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
