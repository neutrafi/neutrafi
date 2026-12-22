use super::*;

#[test]
fn settings_without_software_volume_load_at_unity() {
    // A state.json written before the field existed must keep its routes.
    let settings: DeviceSettings =
        serde_json::from_str(r#"{"routes":[],"groups":[],"deviceProfiles":{},"activeRouteId":null,"abPair":[],"followSystemOutput":true,"fallback":"system","returnWhenReappears":false}"#)
            .expect("legacy settings");
    assert_eq!(settings.software_volume, 1.0);
}

#[test]
fn settings_round_trip_and_corrupt_files_stay_put() {
    let temp = TempDir::new();
    let path = temp.path.join("devices").join("state.json");
    let mut settings = DeviceSettings::default();
    settings.routes.push(StoredRoute {
        id: "route-main".to_string(),
        name: "Main".to_string(),
        device_id: "dev-a".to_string(),
        left_channel: 1,
        right_channel: 2,
        mode: "stereo".to_string(),
        trim_db: -1.5,
        balance: 0,
        extra: BTreeMap::new(),
    });
    settings
        .device_profiles
        .insert("dev-a".to_string(), Some("flat".to_string()));
    settings.save(&path).expect("save");
    let loaded = DeviceSettings::load(&path).expect("load");
    assert_eq!(loaded.routes.len(), 1);
    assert_eq!(
        loaded
            .device_profiles
            .get("dev-a")
            .cloned()
            .flatten()
            .as_deref(),
        Some("flat")
    );

    fs::write(&path, "not json").expect("corrupt");
    let fallback = DeviceSettings::load(&path).expect("corrupt is non-fatal");
    assert!(fallback.routes.is_empty());
    assert_eq!(fs::read_to_string(&path).unwrap(), "not json");
}

#[test]
fn outputs_state_seeds_a_route_and_reports_capabilities() {
    let temp = TempDir::new();
    let profiles = profiles(&temp);
    let mut output = sample_output("dev-a", "Main Output");
    output.is_default_output = true;
    let service = service_with(vec![output], Vec::new());
    let mut settings = DeviceSettings::default();
    let state = build_outputs_state(
        &service,
        &mut settings,
        &profiles,
        &crate::config::OutputsConfig::default(),
    )
    .expect("state");
    assert_eq!(state.platform, nf_devices::Platform::current().as_str());
    assert_eq!(state.devices.len(), 1);
    assert_eq!(state.devices[0].id, "dev-a");
    assert_eq!(state.devices[0].volume, "hardware");
    assert!(state.devices[0].capabilities.volume);
    assert_eq!(
        state.devices[0].capabilities.sample_rate,
        cfg!(any(target_os = "macos", target_os = "linux"))
    );
    assert_eq!(state.routes.len(), 1);
    assert_eq!(state.active_output_id.as_deref(), Some("dev-a"));
    assert_eq!(
        state.active_route_id.as_deref(),
        Some(state.routes[0].id.as_str())
    );
    assert!(state.capabilities.default_output);
    assert_eq!(state.capabilities.group_playback, cfg!(target_os = "macos"));
    assert!(state.profiles.iter().any(|profile| profile.id == "flat"));
}

#[test]
fn applying_a_route_switches_output_and_activates_its_profile() {
    let temp = TempDir::new();
    let profiles = profiles(&temp);
    let service = service_with(
        vec![
            sample_output("dev-a", "Main Output"),
            sample_output("dev-b", "Nearfields"),
        ],
        Vec::new(),
    );
    let mut settings = DeviceSettings::default();
    settings.groups.push(StoredGroup {
        id: "group-a".to_string(),
        name: "Pair".to_string(),
        sample_rate: 48_000.0,
        destinations: vec![StoredDestination {
            route_id: "route-b".to_string(),
            muted: false,
            trim_db: 0.0,
            extra: BTreeMap::new(),
        }],
        playing: false,
        notice: None,
        extra: BTreeMap::new(),
    });
    build_outputs_state(
        &service,
        &mut settings,
        &profiles,
        &crate::config::OutputsConfig::default(),
    )
    .expect("state");
    settings
        .device_profiles
        .insert("dev-b".to_string(), Some("flat".to_string()));
    let route_b = settings
        .routes
        .iter()
        .find(|route| route.device_id == "dev-b")
        .expect("route b")
        .id
        .clone();
    apply_route_id(&service, &mut settings, &profiles, &route_b).expect("apply");
    assert_eq!(
        service.backend().default_output_uid().unwrap().as_deref(),
        Some("dev-b")
    );
    assert_eq!(profiles.list().unwrap().active_id.as_deref(), Some("flat"));
    assert_eq!(settings.active_route_id.as_deref(), Some(route_b.as_str()));
}

#[test]
fn an_unplugged_device_marks_its_routes_unavailable() {
    let temp = TempDir::new();
    let profiles = profiles(&temp);
    let service = service_with(vec![sample_output("dev-a", "Main Output")], Vec::new());
    let mut settings = DeviceSettings::default();
    let outputs_config = crate::config::OutputsConfig::default();
    build_outputs_state(&service, &mut settings, &profiles, &outputs_config).expect("seeded state");
    let missing = service_with(Vec::new(), Vec::new());
    let state = build_outputs_state(&missing, &mut settings, &profiles, &outputs_config)
        .expect("missing state");
    assert!(state.devices.is_empty());
    assert!(state.routes.iter().all(|route| route.unavailable));
    assert!(state.active_output_id.is_none());
}

#[test]
fn an_output_change_applies_and_announces_a_newly_active_profile() {
    let temp = TempDir::new();
    let store = profiles(&temp);
    let mut room = store.get("flat").expect("flat");
    room.id = "room".to_string();
    room.name = "Room".to_string();
    store.save(&room).expect("save room");
    let before = store.active_id().expect("active");
    store.activate("room").expect("activate room");

    let applied = std::cell::RefCell::new(Vec::new());
    let notified = std::cell::Cell::new(false);
    finish_profile_switch(
        &store,
        before.as_deref(),
        |profile| {
            applied.borrow_mut().push(profile.id.clone());
            Ok(())
        },
        || notified.set(true),
    )
    .expect("switch");
    assert_eq!(*applied.borrow(), vec!["room".to_string()]);
    assert!(notified.get());

    // No profile change means no apply and no event.
    let notified = std::cell::Cell::new(false);
    finish_profile_switch(
        &store,
        Some("room"),
        |_| panic!("unchanged profile must not apply"),
        || notified.set(true),
    )
    .expect("same profile");
    assert!(!notified.get());

    // A failed apply must not announce the change.
    let notified = std::cell::Cell::new(false);
    let error = finish_profile_switch(
        &store,
        Some("flat"),
        |_| Err(CommandError::new("correction.invalid", "broken profile")),
        || notified.set(true),
    )
    .expect_err("apply failed");
    assert_eq!(error.code, "correction.invalid");
    assert!(!notified.get());
}

#[test]
fn outputs_state_names_the_live_device_while_the_engine_relinks() {
    let temp = TempDir::new();
    let profiles = profiles(&temp);
    let mut live = sample_output("dev-b", "Desk B");
    live.is_default_output = true;
    let service = service_with(vec![sample_output("dev-a", "Desk A"), live], Vec::new());
    let mut settings = DeviceSettings::default();
    let state = build_outputs_state(
        &service,
        &mut settings,
        &profiles,
        &crate::config::OutputsConfig::default(),
    )
    .expect("state");
    assert_eq!(state.active_output_id.as_deref(), Some("dev-b"));
    let defaults: Vec<&str> = state
        .devices
        .iter()
        .filter(|device| device.default_output)
        .map(|device| device.id.as_str())
        .collect();
    assert_eq!(defaults, ["dev-b"]);
}

#[test]
fn a_sound_server_volume_is_named_system_not_hardware() {
    let temp = TempDir::new();
    let profiles = profiles(&temp);
    let mut output = sample_output("dev-a", "Main Output");
    output.is_default_output = true;
    if let Some(volume) = output.volume.as_mut() {
        volume.path = "system".to_string();
    }
    let service = service_with(vec![output], Vec::new());
    let state = build_outputs_state(
        &service,
        &mut DeviceSettings::default(),
        &profiles,
        &crate::config::OutputsConfig::default(),
    )
    .expect("state");
    assert_eq!(state.devices[0].volume, "system");
    assert!(state.devices[0].capabilities.volume);
}

#[test]
fn the_active_route_follows_an_output_the_system_chose() {
    let temp = TempDir::new();
    let profiles = profiles(&temp);
    let config = crate::config::OutputsConfig::default();
    let service = service_with(
        vec![
            sample_output("dev-a", "Desk A"),
            sample_output("dev-b", "Desk B"),
        ],
        Vec::new(),
    );
    let backend = service.backend();
    backend.set_default_output("dev-a").unwrap();
    let mut settings = DeviceSettings::default();
    let mut active_device = || {
        follow_output_in_use(
            &mut settings,
            &backend.default_output_uid().unwrap().unwrap(),
        );
        let state = build_outputs_state(&service, &mut settings, &profiles, &config).unwrap();
        let active = state.active_route_id?;
        let route = state.routes.into_iter().find(|route| route.id == active)?;
        Some(route.device_id)
    };
    assert_eq!(active_device().as_deref(), Some("dev-a"));
    // The user picks the other output in the system's own sound menu.
    backend.set_default_output("dev-b").unwrap();
    assert_eq!(active_device().as_deref(), Some("dev-b"));
}

#[test]
fn an_output_without_a_route_leaves_no_route_in_use() {
    let temp = TempDir::new();
    let profiles = profiles(&temp);
    let config = crate::config::OutputsConfig::default();
    let mut settings = DeviceSettings::default();
    let first = service_with(vec![sample_output("dev-a", "Desk A")], Vec::new());
    build_outputs_state(&first, &mut settings, &profiles, &config).unwrap();
    let mut new = sample_output("dev-new", "Headphones");
    new.is_default_output = true;
    let service = service_with(vec![sample_output("dev-a", "Desk A"), new], Vec::new());
    follow_output_in_use(&mut settings, "dev-new");
    let state = build_outputs_state(&service, &mut settings, &profiles, &config).unwrap();
    assert_eq!(state.active_output_id.as_deref(), Some("dev-new"));
    assert_eq!(state.active_route_id, None);
}
