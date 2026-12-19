use super::*;

#[test]
fn missing_device_settings_load_as_defaults() {
    let temp = TempDir::new();
    let loaded = DeviceSettings::load(&temp.path.join("absent.json")).expect("missing is fine");
    assert!(loaded.routes.is_empty());
    assert_eq!(loaded.software_volume, 1.0);
}

#[test]
fn a_directory_where_settings_belong_is_an_io_error() {
    let temp = TempDir::new();
    assert!(matches!(
        DeviceSettings::load(&temp.path),
        Err(SettingsError::Io(_))
    ));
    assert!(matches!(
        AppsSettings::load(&temp.path),
        Err(SettingsError::Io(_))
    ));
}

#[test]
fn apps_settings_round_trip_and_create_their_folder() {
    let temp = TempDir::new();
    let path = temp.path.join("devices").join("apps.json");
    let mut settings = AppsSettings::default();
    settings.apps.push(spotify_level(30));
    settings.save(&path).expect("save creates the folder");
    assert_eq!(AppsSettings::load(&path).expect("load"), settings);
    let text = fs::read_to_string(&path).expect("read");
    assert!(text.ends_with("}\n"), "file ends with a newline: {text:?}");
    assert!(!path.with_extension("json.tmp").exists());
}

#[test]
fn saving_again_replaces_the_previous_file() {
    let temp = TempDir::new();
    let path = temp.path.join("apps.json");
    let mut settings = AppsSettings::default();
    settings.apps.push(spotify_level(10));
    settings.save(&path).expect("first save");
    settings.apps[0].level = 80;
    settings.save(&path).expect("second save");
    assert_eq!(AppsSettings::load(&path).expect("load").apps[0].level, 80);
}

#[test]
fn unknown_app_fields_survive_a_round_trip() {
    let temp = TempDir::new();
    let path = temp.path.join("apps.json");
    fs::write(
        &path,
        r#"{"apps":[{"identifier":"com.x","name":"X","level":10,"muted":false,"future":"keep"}]}"#,
    )
    .expect("write");
    let loaded = AppsSettings::load(&path).expect("load");
    assert_eq!(
        loaded.apps[0].extra.get("future").and_then(|v| v.as_str()),
        Some("keep")
    );
    loaded.save(&path).expect("save");
    assert!(fs::read_to_string(&path)
        .unwrap()
        .contains("\"future\": \"keep\""));
}

#[test]
fn corrupt_or_empty_app_settings_fall_back_to_defaults() {
    let temp = TempDir::new();
    let path = temp.path.join("apps.json");
    for text in ["{", "", "[1,2]"] {
        fs::write(&path, text).expect("write");
        let loaded = AppsSettings::load(&path).expect("corrupt is non-fatal");
        assert!(loaded.apps.is_empty(), "input {text:?}");
    }
}

#[test]
fn app_settings_without_an_apps_key_load_empty() {
    let temp = TempDir::new();
    let path = temp.path.join("apps.json");
    fs::write(&path, "{}").expect("write");
    assert!(AppsSettings::load(&path).expect("load").apps.is_empty());
}
