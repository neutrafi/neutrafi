use super::*;

#[test]
fn list_holds_playing_pinned_changed_and_omits_hidden() {
    let service = per_app_service(vec![
        sample_process("com.tidal.app", "Tidal", 11),
        sample_process("com.spotify.client", "Spotify", 10),
    ]);
    let mut settings = AppsSettings::default();
    settings.apps.push(spotify_level(40));
    settings.apps.push(StoredAppLevel {
        identifier: "com.hidden.app".to_string(),
        name: "Hidden Player".to_string(),
        level: 25,
        muted: true,
        extra: BTreeMap::new(),
    });
    let apps_config = crate::config::AppsConfig {
        pinned_apps: vec![
            crate::config::ExcludedApp {
                name: "Pinned".to_string(),
                identifier: "com.pinned.app".to_string(),
            },
            crate::config::ExcludedApp {
                name: "Spotify".to_string(),
                identifier: "com.spotify.client".to_string(),
            },
        ],
        hidden_apps: vec![crate::config::ExcludedApp {
            name: "Hidden Player".to_string(),
            identifier: "com.hidden.app".to_string(),
        }],
        ..Default::default()
    };

    let state = build_apps_state(&service, &settings, &apps_config).expect("apps state");
    let names: Vec<&str> = state.apps.iter().map(|app| app.name.as_str()).collect();
    assert_eq!(names, vec!["Pinned", "Spotify", "Tidal"]);

    let spotify = state
        .apps
        .iter()
        .find(|app| app.identifier == "com.spotify.client")
        .expect("spotify row");
    assert!(spotify.playing && spotify.pinned && spotify.changed);
    assert_eq!(spotify.level, 40);

    let tidal = state
        .apps
        .iter()
        .find(|app| app.identifier == "com.tidal.app")
        .expect("tidal row");
    assert!(tidal.playing && !tidal.pinned && !tidal.changed);
    assert_eq!(tidal.level, 100);

    let pinned = state
        .apps
        .iter()
        .find(|app| app.identifier == "com.pinned.app")
        .expect("pinned row");
    assert!(!pinned.playing && pinned.pinned && !pinned.changed);
    assert_eq!(pinned.status, "waiting");

    assert!(!state
        .apps
        .iter()
        .any(|app| app.identifier == "com.hidden.app"));
    let hidden = state
        .hidden_apps
        .iter()
        .find(|app| app.identifier == "com.hidden.app")
        .expect("hidden row");
    assert_eq!(hidden.name, "Hidden Player");
    assert_eq!(hidden.level, 25);
    assert!(hidden.muted && hidden.changed);
    assert_eq!(settings.apps.len(), 2);
}

#[test]
fn system_mixer_uses_process_level_and_saves_changes() {
    let mut first = sample_process("com.spotify.client", "Spotify", 10);
    first.level = Some(55);
    first.muted = Some(true);
    let mut second = sample_process("com.spotify.client", "Spotify", 11);
    second.level = Some(20);
    second.muted = Some(false);
    let backend = FakeBackend::with_devices(vec![sample_output("dev-a", "Main Output")])
        .with_process_capability(ProcessAudioCapability::system_mixer(150, "mixer"));
    backend.set_processes(vec![first, second]);
    let service = DeviceService::new(Box::new(backend.clone()));
    let mut settings = AppsSettings::default();
    let pinned = StoredAppLevel {
        identifier: "com.pinned.app".to_string(),
        name: "Pinned".to_string(),
        level: 70,
        muted: true,
        extra: BTreeMap::new(),
    };
    settings.apps.push(pinned);
    let apps_config = crate::config::AppsConfig {
        pinned_apps: vec![crate::config::ExcludedApp {
            name: "Pinned".to_string(),
            identifier: "com.pinned.app".to_string(),
        }],
        ..Default::default()
    };

    let state = build_apps_state(&service, &settings, &apps_config).expect("apps state");
    assert!(state.capabilities.system_mixer);
    assert_eq!(state.capabilities.max_level, 150);
    let spotify = state
        .apps
        .iter()
        .find(|app| app.identifier == "com.spotify.client")
        .expect("spotify row");
    assert_eq!(spotify.level, 55, "first process wins");
    assert!(spotify.muted && spotify.playing && !spotify.changed);
    let pinned_row = state
        .apps
        .iter()
        .find(|app| app.identifier == "com.pinned.app")
        .expect("pinned row");
    assert_eq!(pinned_row.level, 70);
    assert!(pinned_row.muted && !pinned_row.playing && pinned_row.changed);

    set_app_level(
        &service,
        &mut settings,
        &apps_config,
        "com.spotify.client",
        180.0,
    )
    .expect("level");
    assert!(backend
        .list_audio_processes()
        .unwrap()
        .iter()
        .all(|process| process.level == Some(150)));
    let saved = settings
        .apps
        .iter()
        .find(|entry| entry.identifier == "com.spotify.client")
        .expect("saved spotify");
    assert_eq!(saved.level, 150);
    assert!(saved.muted);

    set_app_muted(
        &service,
        &mut settings,
        &apps_config,
        "com.spotify.client",
        false,
    )
    .expect("mute");
    assert!(backend
        .list_audio_processes()
        .unwrap()
        .iter()
        .all(|process| process.muted == Some(false)));
    let state = build_apps_state(&service, &settings, &apps_config).expect("apps state");
    let spotify = state
        .apps
        .iter()
        .find(|app| app.identifier == "com.spotify.client")
        .expect("spotify row");
    assert_eq!(spotify.level, 150);
    assert!(!spotify.muted && spotify.changed);
}

#[test]
fn per_app_capability_advertises_boost_to_200_percent() {
    let capability = ProcessAudioCapability::per_app("taps");
    assert_eq!(capability.max_level, 200);
    let service = per_app_service(Vec::new());
    let mut settings = AppsSettings::default();
    let apps_config = crate::config::AppsConfig::default();
    set_app_level(
        &service,
        &mut settings,
        &apps_config,
        "com.spotify.client",
        150.0,
    )
    .expect("boost");
    assert_eq!(settings.apps[0].level, 150);
    let state = build_apps_state(&service, &settings, &apps_config).expect("apps state");
    assert_eq!(state.capabilities.max_level, 200);
    assert_eq!(state.apps[0].level, 150);
    settings.apps[0].level = 250;
    let state = build_apps_state(&service, &settings, &apps_config).expect("apps state");
    assert_eq!(state.apps[0].level, 200);
}

#[test]
fn hidden_app_is_reachable_by_exact_identifier_only() {
    let service = per_app_service(Vec::new());
    let settings = AppsSettings::default();
    let apps_config = crate::config::AppsConfig {
        hidden_apps: vec![crate::config::ExcludedApp {
            name: "Hidden".to_string(),
            identifier: "com.hidden.app".to_string(),
        }],
        ..Default::default()
    };
    assert_eq!(
        resolve_app_identifier(&service, &settings, &apps_config, "com.hidden.app").unwrap(),
        "com.hidden.app"
    );
    assert!(resolve_app_identifier(&service, &settings, &apps_config, "Hidden").is_err());
}

#[test]
fn identifier_validation_matches_the_ui_contract() {
    for valid in [
        "com.vendor.app".to_string(),
        "spotify.exe".to_string(),
        "firefox".to_string(),
        "Some App.exe".to_string(),
        "a".repeat(256),
    ] {
        assert_eq!(validate_identifier(&valid).unwrap(), valid);
    }
    for invalid in [
        String::new(),
        " leading".to_string(),
        "trailing ".to_string(),
        "bad\nid".to_string(),
        "a".repeat(257),
    ] {
        assert!(
            validate_identifier(&invalid).is_err(),
            "expected `{invalid}` to be rejected"
        );
    }
}

#[test]
fn reading_apps_state_does_not_touch_the_settings_file() {
    let temp = TempDir::new();
    let path = temp.path.join("apps.json");
    let service = per_app_service(Vec::new());
    let apps_config = crate::config::AppsConfig::default();
    let settings = AppsSettings {
        apps: vec![spotify_level(55)],
    };
    settings.save(&path).expect("seed settings");
    let good = fs::read_to_string(&path).expect("read good");
    let (state, changed) =
        apply_app_change(&path, &service, &apps_config, |_, _, _| Ok(())).expect("read state");
    assert!(!changed);
    assert_eq!(state.apps.len(), 1);
    assert_eq!(fs::read_to_string(&path).unwrap(), good);

    fs::write(&path, "not { json").expect("corrupt settings");
    let (_, changed) = apply_app_change(&path, &service, &apps_config, |_, _, _| Ok(()))
        .expect("read corrupt state");
    assert!(!changed);
    assert_eq!(fs::read_to_string(&path).unwrap(), "not { json");
}

#[test]
fn adding_a_playing_or_saved_app_pins_it_and_only_a_pinned_app_is_duplicate() {
    let service = per_app_service(vec![sample_process("com.spotify.client", "Spotify", 10)]);
    let mut settings = AppsSettings {
        apps: vec![spotify_level(55)],
    };
    let mut apps_config = crate::config::AppsConfig::default();
    add_app(
        &service,
        &settings,
        &mut apps_config,
        "com.spotify.client",
        None,
    )
    .expect("playing app can be pinned");
    assert_eq!(apps_config.pinned_apps.len(), 1);
    assert_eq!(apps_config.pinned_apps[0].name, "Spotify");
    let error = add_app(
        &service,
        &settings,
        &mut apps_config,
        "com.spotify.client",
        None,
    )
    .expect_err("already pinned");
    assert_eq!(error.code, "apps.duplicate");
    assert!(
        settings.apps.len() == 1,
        "adding does not write a saved level"
    );
    settings.apps.clear();
}
