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
    let state = apply_app_change(
        &path,
        &spotify_service(),
        &crate::config::AppsConfig::default(),
        |_, settings, _| {
            settings.apps.push(spotify_level(55));
            Ok(())
        },
    )
    .expect("change");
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
    let state = apply_app_change(
        &path,
        &spotify_service(),
        &crate::config::AppsConfig::default(),
        |_, _, _| Ok(()),
    )
    .expect("no-op change");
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
