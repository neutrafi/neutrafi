use super::*;
use crate::device_commands::volume::save_explained_later;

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

#[test]
fn a_damaged_settings_file_loads_defaults_and_is_kept_aside() {
    let temp = TempDir::new();
    // A file cut short, and one with bytes that are not text.
    for damaged in [&b"{\"routes\":[{\"id\""[..], &[0xff, 0xfe, 0x00][..]] {
        let devices = temp.path.join("state.json");
        fs::write(&devices, damaged).expect("damage devices");
        let settings = DeviceSettings::load(&devices).expect("devices still open");
        settings.save(&devices).expect("save devices");
        let kept = fs::read(devices.with_extension("json.bad")).expect("devices kept");
        assert_eq!(kept, damaged);

        let apps = temp.path.join("apps.json");
        fs::write(&apps, damaged).expect("damage apps");
        let settings = AppsSettings::load(&apps).expect("apps still open");
        settings.save(&apps).expect("save apps");
        let kept = fs::read(apps.with_extension("json.bad")).expect("apps kept");
        assert_eq!(kept, damaged);
    }
}

#[cfg(unix)]
#[test]
fn a_save_keeps_the_permissions_of_the_file() {
    use std::os::unix::fs::PermissionsExt;
    let temp = TempDir::new();
    let path = temp.path.join("state.json");
    DeviceSettings::default().save(&path).expect("first save");
    fs::set_permissions(&path, fs::Permissions::from_mode(0o600)).expect("private");
    DeviceSettings::default().save(&path).expect("second save");
    let mode = fs::metadata(&path).expect("metadata").permissions().mode();
    assert_eq!(mode & 0o777, 0o600);
}

#[test]
fn a_start_of_audio_does_not_wait_for_the_settings_lock() {
    let temp = TempDir::new();
    let path = temp.path.join("state.json");
    let (sender, returned) = std::sync::mpsc::channel();
    let group_change = settings_guard();
    let saved = path.clone();
    std::thread::spawn(move || {
        save_explained_later(saved);
        let _ = sender.send(());
    });
    let returned = returned.recv_timeout(Duration::from_secs(5));
    drop(group_change);
    returned.expect("a group that starts system audio holds the lock itself");
    let asked = std::time::Instant::now();
    while !DeviceSettings::load(&path).is_ok_and(|settings| settings.system_audio_explained) {
        assert!(asked.elapsed() < Duration::from_secs(20), "never saved");
        std::thread::sleep(Duration::from_millis(10));
    }
}
