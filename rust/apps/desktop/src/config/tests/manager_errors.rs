use super::*;

#[test]
pub(super) fn unreadable_config_path_reports_read_error() {
    let temp = TempDir::new();
    // A folder where the file should be cannot be read as text.
    let path = temp.path.join("config.toml");
    fs::create_dir_all(&path).unwrap();
    let snapshot = ConfigManager::open(path).snapshot();
    let error = snapshot.error.expect("read error reported");
    assert_eq!(error.code, "io");
    assert!(error.message.starts_with("Could not read config file"));
    assert_eq!(snapshot.config, UserConfig::default());
}

#[test]
pub(super) fn file_in_place_of_parent_folder_reports_io_error_and_keeps_defaults() {
    let temp = TempDir::new();
    // The parent is a file, so the config path cannot be read or created.
    let blocker = temp.path.join("blocker");
    fs::write(&blocker, "not a folder").unwrap();
    let path = blocker.join("config.toml");
    let snapshot = ConfigManager::open(path).snapshot();
    let error = snapshot.error.expect("io error reported");
    assert_eq!(error.code, "io");
    // Windows reports the path as missing, so the app tries to create the file; Unix reports "not a directory".
    let verb = if cfg!(windows) { "create" } else { "read" };
    assert!(
        error
            .message
            .starts_with(&format!("Could not {verb} config file")),
        "{}",
        error.message
    );
    assert_eq!(snapshot.config, UserConfig::default());
    assert_eq!(fs::read_to_string(&blocker).unwrap(), "not a folder");
}

#[test]
pub(super) fn bad_section_patches_are_refused_and_disk_is_untouched() {
    let temp = TempDir::new();
    let path = temp.path.join("config.toml");
    let manager = ConfigManager::open(path.clone());
    let before = fs::read_to_string(&path).unwrap();
    let cases = [
        (
            "no_such_section",
            serde_json::json!({"a": 1}),
            "config.unknown_section",
        ),
        ("general", serde_json::json!(5), "config.invalid"),
        ("general", serde_json::json!("text"), "config.invalid"),
        ("general", serde_json::json!([1, 2]), "config.invalid"),
    ];
    for (section, value, code) in cases {
        let error = manager
            .set_section(section, &value)
            .expect_err("bad patch refused");
        assert_eq!(error.code, code, "section {section}");
        assert_eq!(error.key.as_deref(), Some(section));
        assert_eq!(fs::read_to_string(&path).unwrap(), before);
    }
}

#[test]
pub(super) fn unknown_section_error_names_the_section_in_message() {
    let temp = TempDir::new();
    let manager = ConfigManager::open(temp.path.join("config.toml"));
    let error = manager
        .set_section("missing", &serde_json::json!({}))
        .expect_err("unknown section");
    assert_eq!(error.message, "Unknown config section `missing`.");
    assert_eq!(error.line, None);
}

#[test]
pub(super) fn reload_after_file_removed_falls_back_to_defaults_once() {
    let temp = TempDir::new();
    let path = temp.path.join("config.toml");
    fs::write(&path, "[general]\nreminder_months = 6\n").unwrap();
    let manager = ConfigManager::open(path.clone());
    assert_eq!(manager.config().general.reminder_months, 6);
    fs::remove_file(&path).unwrap();
    let snapshot = manager.reload_external().expect("removal is a change");
    assert_eq!(snapshot.config, UserConfig::default());
    assert!(snapshot.error.is_none());
    assert!(manager.reload_external().is_none(), "second read is quiet");
}

#[test]
pub(super) fn reload_when_path_becomes_unreadable_reports_once() {
    let temp = TempDir::new();
    let path = temp.path.join("config.toml");
    fs::write(&path, "version = 1\n").unwrap();
    let manager = ConfigManager::open(path.clone());
    fs::remove_file(&path).unwrap();
    fs::create_dir_all(&path).unwrap();
    let snapshot = manager.reload_external().expect("read error is a change");
    let error = snapshot.error.expect("read error kept");
    assert_eq!(error.code, "io");
    assert!(
        manager.reload_external().is_none(),
        "same error is not repeated"
    );
}

#[test]
pub(super) fn reload_of_same_text_is_ignored_and_bad_text_reports_once() {
    let temp = TempDir::new();
    let path = temp.path.join("config.toml");
    fs::write(&path, "version = 1\n").unwrap();
    let manager = ConfigManager::open(path.clone());
    assert!(manager.reload_external().is_none(), "unchanged text");
    fs::write(&path, "[appearance\n").unwrap();
    let snapshot = manager.reload_external().expect("bad text is a change");
    let error = snapshot.error.expect("parse error kept");
    assert_eq!(error.code, "config.syntax");
    assert!(
        manager.reload_external().is_none(),
        "same bad text not repeated"
    );
    fs::write(&path, "version = 1\n").unwrap();
    let recovered = manager.reload_external().expect("fixed file is a change");
    assert!(recovered.error.is_none());
}

#[test]
pub(super) fn empty_file_mid_save_is_not_loaded_as_defaults() {
    let temp = TempDir::new();
    let path = temp.path.join("config.toml");
    fs::write(&path, "[general]\nreminder_months = 6\n").unwrap();
    let manager = ConfigManager::open(path.clone());
    fs::write(&path, "").unwrap();
    assert!(manager.reload_external().is_none());
    assert_eq!(manager.config().general.reminder_months, 6);
}

#[test]
pub(super) fn ensure_file_creates_template_only_when_missing() {
    let temp = TempDir::new();
    let path = temp.path.join("nested").join("config.toml");
    let manager = ConfigManager::open(path.clone());
    fs::remove_file(&path).unwrap();
    let returned = manager.ensure_file().expect("created");
    assert_eq!(returned, path);
    assert_eq!(fs::read_to_string(&path).unwrap(), TEMPLATE);
    fs::write(&path, "[general]\nreminder_months = 1\n").unwrap();
    manager.ensure_file().expect("existing file kept");
    assert_eq!(
        fs::read_to_string(&path).unwrap(),
        "[general]\nreminder_months = 1\n"
    );
}
