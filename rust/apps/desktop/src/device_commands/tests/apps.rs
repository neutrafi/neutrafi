use super::*;

#[test]
fn apps_state_lists_running_processes_but_never_claims_gain() {
    let service = service_with(
        vec![sample_output("dev-a", "Main Output")],
        vec![
            sample_process("com.spotify.client", "Spotify", 10),
            sample_process("com.tidal.app", "TIDAL", 11),
        ],
    );
    let mut settings = AppsSettings::default();
    settings.apps.push(StoredAppLevel {
        identifier: "com.spotify.client".to_string(),
        name: "Spotify".to_string(),
        level: 55,
        muted: false,
        extra: BTreeMap::new(),
    });
    let mut apps_config = crate::config::AppsConfig::default();
    apps_config.excluded_apps.push(crate::config::ExcludedApp {
        name: "REAPER".to_string(),
        identifier: "com.cockos.reaper".to_string(),
    });
    settings.apps.push(StoredAppLevel {
        identifier: "com.cockos.reaper".to_string(),
        name: "REAPER".to_string(),
        level: 100,
        muted: false,
        extra: BTreeMap::new(),
    });
    let state = build_apps_state(&service, &settings, &apps_config).expect("apps state");
    assert_eq!(state.platform, nf_devices::Platform::current().as_str());
    assert_eq!(state.running_apps.len(), 2);
    assert_eq!(state.apps.len(), 3);
    // Rows sort by name: REAPER waiting, Spotify saved and playing, TIDAL playing only.
    assert_eq!(state.apps[0].name, "REAPER");
    assert_eq!(state.apps[0].status, "waiting");
    assert!(state.apps[0].changed && !state.apps[0].playing);
    assert_eq!(state.apps[1].name, "Spotify");
    assert_eq!(state.apps[1].status, "active");
    assert!(state.apps[1].playing && state.apps[1].changed);
    assert_eq!(state.apps[2].name, "TIDAL");
    assert!(state.apps[2].playing && !state.apps[2].changed);
    assert_eq!(state.exclusions.len(), 1);
    assert!(!state.capabilities.per_app_volume);
    assert!(!state.capabilities.per_app_mute);
    assert!(state.capabilities.list_processes);
    assert!(!state.capabilities.exclusions);
    assert!(!state.capabilities.exclusions_applied);
    assert_eq!(state.exclusions[0].status, "unsupported");
    assert!(!state.capabilities.ducking);
}

#[test]
fn exclusion_status_separates_applied_from_not_running() {
    let service = service_with_capability(
        vec![sample_output("dev-a", "Main Output")],
        vec![sample_process_with_object(
            "com.ableton.live",
            "Ableton Live",
            12,
            201,
        )],
        ProcessAudioCapability::listing_with_exclusions("test backend"),
    );
    let settings = AppsSettings::default();
    let mut apps_config = crate::config::AppsConfig::default();
    for (name, identifier) in [
        ("Ableton Live", "com.ableton.live"),
        ("REAPER", "com.cockos.reaper"),
    ] {
        apps_config.excluded_apps.push(crate::config::ExcludedApp {
            name: name.to_string(),
            identifier: identifier.to_string(),
        });
    }

    let state = build_apps_state(&service, &settings, &apps_config).expect("apps state");
    assert!(state.capabilities.exclusions);
    assert!(state.capabilities.exclusions_applied);
    assert_eq!(state.exclusions.len(), 2);
    assert_eq!(state.exclusions[0].status, "applied");
    assert_eq!(state.exclusions[1].status, "not-running");

    let unsupported = service_with(vec![sample_output("dev-a", "Main Output")], Vec::new());
    let state = build_apps_state(&unsupported, &settings, &apps_config).expect("apps state");
    assert!(!state.capabilities.exclusions_applied);
    assert!(state
        .exclusions
        .iter()
        .all(|entry| entry.status == "unsupported"));
}

#[test]
fn apps_state_reports_per_app_control_when_the_backend_has_taps() {
    let service = per_app_service(vec![sample_process("com.spotify.client", "Spotify", 10)]);
    let mut settings = AppsSettings::default();
    settings.apps.push(spotify_level(55));
    let state = build_apps_state(&service, &settings, &crate::config::AppsConfig::default())
        .expect("apps state");
    assert!(state.capabilities.per_app_volume);
    assert!(state.capabilities.per_app_mute);
    assert!(state.capabilities.ducking);
    assert!(state.capabilities.exclusions);
    assert_eq!(state.apps[0].status, "active");
    assert_eq!(state.apps[0].level, 55);
}

#[test]
fn rejected_app_taps_show_no_tap_for_playing_apps_only() {
    assert_eq!(app_level_status(false, true, true), "no-tap");
    assert_eq!(app_level_status(false, true, false), "active");
    assert_eq!(app_level_status(false, false, true), "waiting");
    assert_eq!(app_level_status(true, true, true), "excluded");
}

#[test]
fn level_and_mute_commands_follow_the_backend_capability() {
    let mut settings = AppsSettings::default();
    settings.apps.push(spotify_level(100));
    let apps_config = crate::config::AppsConfig::default();

    let readonly = service_with(vec![sample_output("dev-a", "Main Output")], Vec::new());
    assert!(readonly.backend().app_mixer().is_none());
    let error = set_app_level(
        &readonly,
        &mut settings,
        &apps_config,
        "com.spotify.client",
        40.0,
    )
    .expect_err("listing-only backend");
    assert_eq!(error.code, "apps.per_app_unsupported");
    assert_eq!(error.message, "fake backend");
    let error = set_app_muted(
        &readonly,
        &mut settings,
        &apps_config,
        "com.spotify.client",
        true,
    )
    .expect_err("listing-only backend");
    assert_eq!(error.code, "apps.per_app_unsupported");
    assert_eq!(settings.apps[0].level, 100);
    assert!(!settings.apps[0].muted);

    let taps = per_app_service(vec![
        sample_process("com.spotify.client", "Spotify", 10),
        sample_process("com.tidal.app", "TIDAL", 11),
    ]);
    set_app_level(
        &taps,
        &mut settings,
        &apps_config,
        "COM.SPOTIFY.CLIENT",
        40.4,
    )
    .expect("level");
    assert_eq!(settings.apps[0].level, 40);
    set_app_level(
        &taps,
        &mut settings,
        &apps_config,
        "com.spotify.client",
        150.0,
    )
    .expect("boost");
    assert_eq!(settings.apps[0].level, 150);
    set_app_level(
        &taps,
        &mut settings,
        &apps_config,
        "com.spotify.client",
        260.0,
    )
    .expect("clamped boost");
    assert_eq!(settings.apps[0].level, 200);
    set_app_level(
        &taps,
        &mut settings,
        &apps_config,
        "com.spotify.client",
        -5.0,
    )
    .expect("level");
    assert_eq!(settings.apps[0].level, 0);
    set_app_muted(
        &taps,
        &mut settings,
        &apps_config,
        "com.spotify.client",
        true,
    )
    .expect("mute");
    assert!(settings.apps[0].muted);
    // Setting a playing app that was never saved keeps it listed as changed.
    set_app_level(&taps, &mut settings, &apps_config, "com.tidal.app", 55.0).expect("playing");
    let tidal = settings
        .apps
        .iter()
        .find(|entry| entry.identifier == "com.tidal.app")
        .expect("saved tidal level");
    assert_eq!(tidal.level, 55);
    assert_eq!(tidal.name, "TIDAL");
}

#[test]
fn ducking_needs_the_ducking_capability() {
    let listing = service_with_capability(
        vec![sample_output("dev-a", "Main Output")],
        Vec::new(),
        ProcessAudioCapability::listing_with_exclusions("exclusions only"),
    );
    let error = require_ducking(&listing).expect_err("no per-app peaks");
    assert_eq!(error.code, "apps.ducking_unsupported");
    assert_eq!(error.message, "exclusions only");
    require_ducking(&per_app_service(Vec::new())).expect("taps duck");
}

#[test]
fn apps_state_uses_ducking_from_config() {
    let service = per_app_service(Vec::new());
    let settings = AppsSettings::default();
    let apps_config = crate::config::AppsConfig {
        ducking: false,
        duck_level: 20,
        ..Default::default()
    };
    let state = build_apps_state(&service, &settings, &apps_config).expect("apps state");
    assert!(!state.ducking_enabled);
    assert_eq!(state.duck_level, 20);
}

#[cfg(target_os = "macos")]
#[test]
fn live_controls_allow_boost_and_keep_ducking() {
    let mut settings = AppsSettings::default();
    let mut muted = spotify_level(55);
    muted.muted = true;
    settings.apps.push(muted);
    settings.apps.push(StoredAppLevel {
        identifier: "com.boost.app".to_string(),
        name: "Boost".to_string(),
        level: 155,
        muted: false,
        extra: BTreeMap::new(),
    });
    settings.apps.push(StoredAppLevel {
        identifier: "com.max.app".to_string(),
        name: "Max".to_string(),
        level: 250,
        muted: false,
        extra: BTreeMap::new(),
    });
    let apps_config = crate::config::AppsConfig {
        duck_level: 35,
        ..Default::default()
    };
    let controls = live_app_controls(&settings, &apps_config);
    assert_eq!(controls.levels.len(), 3);
    assert!((controls.levels[0].gain - 0.55).abs() < 1e-6);
    assert!(controls.levels[0].muted);
    assert!((controls.levels[1].gain - 1.55).abs() < 1e-6);
    assert!((controls.levels[2].gain - 2.0).abs() < 1e-6);
    assert!(controls.ducking);
    assert!((controls.duck_level - 0.35).abs() < 1e-6);
    assert_eq!(controls.talk_apps.len(), 4);
}

#[test]
fn levels_wait_with_a_reason_while_nothing_applies_them() {
    let config = crate::config::AppsConfig::default();
    let state_of = |service: &DeviceService, live, group, switch_on| {
        let mut state = build_apps_state(service, &AppsSettings::default(), &config).unwrap();
        show_waiting_levels(&mut state, live, group, switch_on);
        let (volume, mute, detail) = state.capability_summary();
        (state.processing_enabled, volume, mute, detail.unwrap())
    };
    let taps = per_app_service(Vec::new());
    let live = (true, true, true, "test taps".to_string());
    assert_eq!(state_of(&taps, true, false, true), live);
    assert_eq!(state_of(&taps, true, false, false), live);
    // The page says to turn Neutrafi on, which starts the engine.
    assert!(!state_of(&taps, false, false, false).0);
    // Neutrafi is already on: only the idle engine is to blame.
    let idle = state_of(&taps, false, false, true);
    assert_eq!((idle.0, idle.1, idle.2), (true, false, false));
    assert!(idle.3.contains("not processing audio"), "{}", idle.3);
    // A playing group counts as live audio, but it has no app levels.
    for switch_on in [true, false] {
        let group = state_of(&taps, true, true, switch_on);
        assert_eq!((group.0, group.1, group.2), (true, false, false));
        assert!(group.3.contains("while a group plays"), "{}", group.3);
    }

    // The system mixer applies levels without Neutrafi.
    let mixer = service_with_capability(
        vec![sample_output("dev-a", "Main Output")],
        Vec::new(),
        ProcessAudioCapability::system_mixer(150, "mixer"),
    );
    let waits = |service: &DeviceService, live, group, switch_on| {
        let mut state = build_apps_state(service, &AppsSettings::default(), &config).unwrap();
        show_waiting_levels(&mut state, live, group, switch_on);
        state.levels_wait()
    };
    assert_eq!(waits(&taps, true, false, true), None);
    assert!(waits(&taps, false, false, false)
        .unwrap()
        .starts_with("Neutrafi is off."));
    assert!(waits(&taps, false, false, true)
        .unwrap()
        .contains("not processing audio"));
    assert_eq!(waits(&mixer, false, false, false), None);

    let system = (true, true, true, "mixer".to_string());
    assert_eq!(state_of(&mixer, false, false, false), system);
    assert_eq!(state_of(&mixer, false, false, true), system);
}
