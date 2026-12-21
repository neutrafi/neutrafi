use super::*;

fn spotify_service() -> DeviceService {
    service_with(
        vec![sample_output("dev-a", "Main Output")],
        vec![sample_process("com.spotify.client", "Spotify", 10)],
    )
}

#[test]
fn a_changed_app_list_is_saved_and_its_state_returned() {
    let temp = TempDir::new();
    let path = temp.path.join("devices").join("apps.json");
    let (state, changed) = apply_app_change(
        &path,
        &spotify_service(),
        &crate::config::AppsConfig::default(),
        |_, settings, _| {
            settings.apps.push(spotify_level(55));
            Ok(())
        },
    )
    .expect("change");
    assert!(changed, "a changed list is reported once to listeners");
    assert!(state
        .apps
        .iter()
        .any(|app| app.identifier == "com.spotify.client" && app.level == 55));
    let saved = AppsSettings::load(&path).expect("saved file");
    assert_eq!(saved.apps, vec![spotify_level(55)]);
}

#[test]
fn an_unchanged_app_list_returns_state_without_writing_a_file() {
    let temp = TempDir::new();
    let path = temp.path.join("apps.json");
    let (state, changed) = apply_app_change(
        &path,
        &spotify_service(),
        &crate::config::AppsConfig::default(),
        |_, _, _| Ok(()),
    )
    .expect("no-op change");
    assert!(!changed, "an unchanged list emits no event");
    assert_eq!(state.platform, nf_devices::Platform::current().as_str());
    assert!(!path.exists(), "nothing changed, so nothing is written");
}

#[test]
fn a_refused_app_change_leaves_the_saved_file_alone() {
    let temp = TempDir::new();
    let path = temp.path.join("apps.json");
    let refused = apply_app_change(
        &path,
        &spotify_service(),
        &crate::config::AppsConfig::default(),
        |_, settings, _| {
            settings.apps.push(spotify_level(90));
            Err(CommandError::new("apps.refused", "not now"))
        },
    );
    let Err(error) = refused else {
        panic!("a refused change must return its error");
    };
    assert_eq!(error.code, "apps.refused");
    assert!(!path.exists(), "a refused change is never saved");
}

#[test]
fn an_unreadable_app_file_stops_the_change_before_it_runs() {
    let temp = TempDir::new();
    // A directory where the file belongs cannot be read as settings.
    let ran = std::cell::Cell::new(false);
    let result = apply_app_change(
        &temp.path,
        &spotify_service(),
        &crate::config::AppsConfig::default(),
        |_, _, _| {
            ran.set(true);
            Ok(())
        },
    );
    assert!(result.is_err());
    assert!(!ran.get(), "the change never sees the unreadable file");
}

#[test]
fn removing_an_app_returns_it_to_unity_in_the_system_mixer() {
    let temp = TempDir::new();
    let path = temp.path.join("devices").join("apps.json");
    let service = service_with_capability(
        vec![sample_output("dev-a", "Main Output")],
        vec![sample_process("com.spotify.client", "Spotify", 10)],
        ProcessAudioCapability::system_mixer(100, "Windows mixer"),
    );
    let apps_config = crate::config::AppsConfig::default();
    let mut settings = AppsSettings::default();
    set_app_level(
        &service,
        &mut settings,
        &apps_config,
        "com.spotify.client",
        40.0,
    )
    .expect("level");
    set_app_muted(
        &service,
        &mut settings,
        &apps_config,
        "com.spotify.client",
        true,
    )
    .expect("mute");
    settings
        .save(&path)
        .expect("save the level before removing it");

    // The same change `apps_remove` makes to the saved list.
    let (state, changed) = apply_app_change(&path, &service, &apps_config, |_, settings, _| {
        settings
            .apps
            .retain(|entry| !entry.identifier.eq_ignore_ascii_case("com.spotify.client"));
        Ok(())
    })
    .expect("remove");
    assert!(changed);

    let process = service
        .backend()
        .list_audio_processes()
        .expect("processes")
        .into_iter()
        .find(|process| process.bundle_id == "com.spotify.client")
        .expect("Spotify process");
    assert_eq!(
        process.level,
        Some(100),
        "system mixer level returns to 100"
    );
    assert_eq!(process.muted, Some(false), "system mixer mute is cleared");
    let row = state
        .apps
        .iter()
        .find(|app| app.identifier == "com.spotify.client")
        .expect("running Spotify row");
    assert_eq!(row.level, 100);
    assert!(!row.muted);
    assert!(!row.changed);
}

#[test]
fn removing_an_idle_app_level_does_not_apply_it_when_it_plays_again() {
    let temp = TempDir::new();
    let path = temp.path.join("devices").join("apps.json");
    let mut idle = sample_process("com.spotify.client", "Spotify", 10);
    idle.running_output = false;
    let backend = FakeBackend::with_devices(vec![sample_output("dev-a", "Main Output")])
        .with_process_capability(ProcessAudioCapability::system_mixer(100, "Microsoft mixer"));
    backend.set_processes(vec![idle]);
    let service = DeviceService::new(Box::new(backend.clone()));
    let apps_config = crate::config::AppsConfig::default();
    let mut settings = AppsSettings::default();
    set_app_level(
        &service,
        &mut settings,
        &apps_config,
        "com.spotify.client",
        40.0,
    )
    .expect("level");
    set_app_muted(
        &service,
        &mut settings,
        &apps_config,
        "com.spotify.client",
        true,
    )
    .expect("mute");
    settings
        .save(&path)
        .expect("save the level before removing it");

    let (state, _) = apply_app_change(&path, &service, &apps_config, |_, settings, _| {
        settings
            .apps
            .retain(|entry| !entry.identifier.eq_ignore_ascii_case("com.spotify.client"));
        Ok(())
    })
    .expect("remove");
    assert!(!state
        .apps
        .iter()
        .any(|app| app.identifier == "com.spotify.client"));

    // The removed saved level is gone, so a fresh session starts at unity.
    let saved = AppsSettings::load(&path).expect("saved");
    assert!(saved.apps.is_empty());
    backend.set_processes(vec![sample_process("com.spotify.client", "Spotify", 11)]);
    let state = build_apps_state(&service, &saved, &apps_config).expect("state");
    let row = state
        .apps
        .iter()
        .find(|app| app.identifier == "com.spotify.client")
        .expect("Spotify row");
    assert_eq!(row.level, 100);
    assert!(!row.muted);
    assert!(!row.changed);
}
