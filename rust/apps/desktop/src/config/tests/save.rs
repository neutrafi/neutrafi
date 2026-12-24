use super::*;

#[test]
pub(super) fn round_trip_keeps_comments_key_order_and_unknown_keys() {
    let temp = TempDir::new();
    let path = temp.path.join("config.toml");
    let original = r#"# my header
version = 1
my_future_key = "keep me"

[appearance]
# pick a theme
theme = "dark" # trailing note
contrast = 10

[future_section]
answer = 42

[apps]
ducking = true
duck_level = 20
"#;
    fs::write(&path, original).unwrap();
    let manager = ConfigManager::open(path.clone());
    let snapshot = manager.snapshot();
    assert!(snapshot.error.is_none());
    assert_eq!(snapshot.warnings.len(), 2);
    assert!(snapshot
        .warnings
        .iter()
        .any(|warning| warning.key.as_deref() == Some("my_future_key")));
    assert!(snapshot
        .warnings
        .iter()
        .any(|warning| warning.key.as_deref() == Some("future_section")));

    let mut appearance = manager.config().appearance;
    appearance.theme = Theme::Light;
    manager
        .set_section("appearance", &appearance)
        .expect("save");
    let saved = fs::read_to_string(&path).unwrap();
    assert!(saved.contains("# my header"));
    assert!(saved.contains("# pick a theme"));
    assert!(saved.contains("# trailing note"));
    assert!(saved.contains("my_future_key = \"keep me\""));
    assert!(saved.contains("[future_section]\nanswer = 42"));
    assert!(saved.contains("theme = \"light\""));
    let theme_index = saved.find("theme =").unwrap();
    let contrast_index = saved.find("contrast =").unwrap();
    assert!(theme_index < contrast_index);
    let reloaded = ConfigManager::open(path).snapshot();
    assert_eq!(reloaded.config.appearance.theme, Theme::Light);
    assert_eq!(reloaded.config.apps.duck_level, 20);
}

#[test]
pub(super) fn saving_only_changes_changed_values() {
    let temp = TempDir::new();
    let path = temp.path.join("config.toml");
    fs::write(&path, "[appearance]\ntheme = \"light\"\ncontrast = 10\n").unwrap();
    let manager = ConfigManager::open(path.clone());
    let mut general = manager.config().general;
    general.reminder_months = 6;
    manager.set_section("general", &general).expect("save");
    let saved = fs::read_to_string(&path).unwrap();
    assert!(saved.contains("theme = \"light\""));
    assert!(saved.contains("contrast = 10"));
    assert!(saved.contains("[general]\nreminder_months = 6"));
    assert!(!saved.contains("transparency"));
}

#[test]
pub(super) fn save_rereads_disk_and_keeps_an_unseen_external_edit() {
    // Bug 1: edit the file without the watcher, then save another section.
    let temp = TempDir::new();
    let path = temp.path.join("config.toml");
    let manager = ConfigManager::open(path.clone());
    fs::write(
        &path,
        "version = 1\n[general]\nreminder_months = 6\n[appearance]\ncontrast = 12\n",
    )
    .unwrap();
    let mut appearance = manager.config().appearance;
    appearance.theme = Theme::Dark;
    manager
        .set_section("appearance", &appearance)
        .expect("save");
    let saved = fs::read_to_string(&path).unwrap();
    assert!(saved.contains("reminder_months = 6"));
    assert!(saved.contains("theme = \"dark\""));
    assert!(saved.contains("contrast = 12"), "same section: {saved}");
    assert_eq!(
        ConfigManager::open(path).config().general.reminder_months,
        6
    );
}

#[test]
pub(super) fn invalid_disk_edit_refuses_save_and_deleted_file_is_recreated() {
    let temp = TempDir::new();
    let path = temp.path.join("config.toml");
    let manager = ConfigManager::open(path.clone());
    let broken = "version = 1\n[appearance\n";
    fs::write(&path, broken).unwrap();
    let mut appearance = manager.config().appearance;
    appearance.theme = Theme::Dark;
    let error = manager
        .set_section("appearance", &appearance)
        .expect_err("refuses invalid disk file");
    assert_eq!(error.code, "config.invalid");
    assert_eq!(fs::read_to_string(&path).unwrap(), broken);
    fs::remove_file(&path).unwrap();
    manager
        .set_section("appearance", &appearance)
        .expect("recreate");
    let saved = fs::read_to_string(&path).unwrap();
    assert!(saved.contains("# Neutrafi user preferences"));
    assert!(saved.contains("theme = \"dark\""));
}

#[cfg(unix)]
#[test]
pub(super) fn save_keeps_file_permissions() {
    // Bug 2: saving must keep 0600.
    use std::os::unix::fs::PermissionsExt;
    let temp = TempDir::new();
    let path = temp.path.join("config.toml");
    fs::write(&path, "version = 1\n").unwrap();
    fs::set_permissions(&path, fs::Permissions::from_mode(0o600)).unwrap();
    let manager = ConfigManager::open(path.clone());
    let mut general = manager.config().general;
    general.reminder_months = 6;
    manager.set_section("general", &general).expect("save");
    let mode = fs::metadata(&path).unwrap().permissions().mode() & 0o777;
    assert_eq!(mode, 0o600);
}

#[test]
pub(super) fn inline_dotted_and_array_of_tables_load_and_save() {
    // Bug 3: inline tables, dotted keys and [[apps.excluded_apps]].
    let temp = TempDir::new();
    let path = temp.path.join("config.toml");
    fs::write(&path, "version = 1\nappearance = { theme = \"dark\" }\n").unwrap();
    let manager = ConfigManager::open(path.clone());
    assert_eq!(manager.config().appearance.theme, Theme::Dark);
    let mut appearance = manager.config().appearance;
    appearance.contrast = 42;
    manager
        .set_section("appearance", &appearance)
        .expect("inline save");
    let saved = fs::read_to_string(&path).unwrap();
    assert!(saved.contains("appearance = { theme = \"dark\""), "{saved}");
    let loaded = ConfigManager::open(path.clone()).snapshot();
    assert!(loaded.error.is_none());
    assert_eq!(loaded.config.appearance.theme, Theme::Dark);
    assert_eq!(loaded.config.appearance.contrast, 42);

    fs::write(
        &path,
        "version = 1\nappearance.theme = \"dark\"\nappearance.contrast = 10\n",
    )
    .unwrap();
    let manager = ConfigManager::open(path.clone());
    let mut appearance = manager.config().appearance;
    appearance.theme = Theme::Light;
    manager
        .set_section("appearance", &appearance)
        .expect("dotted save");
    let saved = fs::read_to_string(&path).unwrap();
    assert!(saved.contains("appearance.theme = \"light\""), "{saved}");
    assert!(saved.contains("appearance.contrast = 10"));
    let loaded = ConfigManager::open(path.clone()).snapshot();
    assert!(loaded.error.is_none());
    assert_eq!(loaded.config.appearance.theme, Theme::Light);

    fs::write(
            &path,
            "version = 1\n[[apps.excluded_apps]]\nname = \"REAPER\"\nidentifier = \"com.cockos.reaper\"\nkeep = \"yes\"\n",
        )
        .unwrap();
    let manager = ConfigManager::open(path.clone());
    let snapshot = manager.snapshot();
    assert!(snapshot.error.is_none());
    assert_eq!(snapshot.config.apps.excluded_apps.len(), 1);
    assert!(snapshot
        .warnings
        .iter()
        .any(|warning| warning.key.as_deref() == Some("apps.excluded_apps[0].keep")));
    let mut apps = manager.config().apps;
    apps.excluded_apps[0].name = "REAPER 7".to_string();
    manager.set_section("apps", &apps).expect("aot save");
    let saved = fs::read_to_string(&path).unwrap();
    assert!(saved.contains("[[apps.excluded_apps]]"), "{saved}");
    assert!(saved.contains("name = \"REAPER 7\""), "{saved}");
    assert!(saved.contains("keep = \"yes\""), "{saved}");
}

#[test]
pub(super) fn failed_replace_keeps_target_and_removes_temporary_file() {
    // Bug 4: failed rename leaves the old path and cleans the temp file.
    let temp = TempDir::new();
    let target = temp.path.join("config.toml");
    fs::create_dir(&target).unwrap();
    assert!(write_atomic(&target, "version = 1\n").is_err());
    assert!(target.is_dir());
    let leftovers: Vec<_> = fs::read_dir(&temp.path)
        .unwrap()
        .filter_map(Result::ok)
        .filter(|entry| entry.file_name().to_string_lossy().contains(".tmp-"))
        .collect();
    assert!(leftovers.is_empty());
}

#[test]
pub(super) fn partial_section_keeps_other_fields() {
    // Bug 6: a partial section merges over the disk section.
    let temp = TempDir::new();
    let path = temp.path.join("config.toml");
    fs::write(
        &path,
        "version = 1\n[appearance]\ntheme = \"light\"\naccent = \"#112233\"\ncontrast = 12\n",
    )
    .unwrap();
    let manager = ConfigManager::open(path.clone());
    manager
        .set_section("appearance", &serde_json::json!({ "theme": "dark" }))
        .expect("partial save");
    let saved = manager.snapshot();
    assert_eq!(saved.config.appearance.theme, Theme::Dark);
    assert_eq!(saved.config.appearance.accent, "#112233");
    assert_eq!(saved.config.appearance.contrast, 12);
    manager
        .set_section("general", &serde_json::json!({ "reminder_months": 6 }))
        .expect("partial general");
    assert_eq!(manager.config().general.reminder_months, 6);
}

#[cfg(unix)]
#[test]
pub(super) fn symlink_is_kept_and_target_is_written() {
    use std::os::unix::fs::symlink;
    let temp = TempDir::new();
    let target = temp.path.join("dotfiles-config.toml");
    fs::write(
        &target,
        "# dotfile\nversion = 1\n[appearance]\ntheme = \"dark\"\n",
    )
    .unwrap();
    let link = temp.path.join("config.toml");
    symlink(&target, &link).expect("symlink");
    let manager = ConfigManager::open(link.clone());
    let mut appearance = manager.config().appearance;
    appearance.theme = Theme::Light;
    manager
        .set_section("appearance", &appearance)
        .expect("save");
    assert!(fs::symlink_metadata(&link)
        .unwrap()
        .file_type()
        .is_symlink());
    let saved = fs::read_to_string(&target).unwrap();
    assert!(saved.contains("# dotfile"));
    assert!(saved.contains("theme = \"light\""));
    assert_eq!(fs::read_link(&link).unwrap(), target);
}

#[cfg(unix)]
#[test]
pub(super) fn a_symlink_pointed_at_another_file_is_followed() {
    use std::os::unix::fs::symlink;
    let temp = TempDir::new();
    let [first, second] = ["first", "second"].map(|folder| {
        fs::create_dir(temp.path.join(folder)).unwrap();
        temp.path.join(folder).join("dotfile.toml")
    });
    fs::write(&first, "[general]\nreminder_months = 0\n").unwrap();
    fs::write(&second, "[general]\nreminder_months = 6\n").unwrap();
    let link = temp.path.join("config.toml");
    symlink(&first, &link).unwrap();
    let manager = ConfigManager::open(link.clone());
    let (sender, receiver) = mpsc::channel();
    manager
        .watch(move |snapshot| {
            let _ = sender.send(snapshot);
        })
        .expect("watch");

    let new_link = temp.path.join("new-link");
    symlink(&second, &new_link).unwrap();
    fs::rename(&new_link, &link).unwrap();
    wait_for_reminder(&receiver, 6);

    let mut general = manager.config().general;
    general.reminder_months = 1;
    manager.set_section("general", &general).expect("save");
    let text = |path| fs::read_to_string(path).unwrap();
    assert!(text(&second).contains("reminder_months = 1"));
    assert!(text(&first).contains("reminder_months = 0"), "left alone");

    fs::write(&second, "[general]\nreminder_months = 3\n").unwrap();
    wait_for_reminder(&receiver, 3);
}

#[test]
pub(super) fn two_outputs_preferences_changed_together_are_both_kept() {
    let temp = TempDir::new();
    let manager = ConfigManager::open(temp.path.join("config.toml"));
    for on in [false, true, false, true, false, true, false, true] {
        let together = std::sync::Barrier::new(2);
        std::thread::scope(|threads| {
            threads.spawn(|| {
                together.wait();
                manager.change_outputs(|outputs| outputs.follow_system_output = on)
            });
            threads.spawn(|| {
                together.wait();
                manager.change_outputs(|outputs| outputs.return_when_reappears = on)
            });
        });
        let outputs = manager.config().outputs;
        assert_eq!(
            [outputs.follow_system_output, outputs.return_when_reappears],
            [on, on]
        );
    }
}

#[test]
pub(super) fn an_empty_read_mid_save_keeps_the_current_settings() {
    let temp = TempDir::new();
    let path = temp.path.join("config.toml");
    fs::write(&path, "[appearance]\ntheme = \"dark\"\n").unwrap();
    let manager = ConfigManager::open(path.clone());

    fs::write(&path, "").unwrap();
    assert!(manager.reload_external().is_none());
    assert_eq!(manager.config().appearance.theme, Theme::Dark);

    fs::write(&path, "[appearance]\ntheme = \"light\"\n").unwrap();
    let snapshot = manager.reload_external().expect("finished save reported");
    assert_eq!(snapshot.config.appearance.theme, Theme::Light);
}

// `fs::write` truncates first. Under load the watcher can read that empty
// file (defaults, reminder 3) before the text lands, so skip until the value
// we wrote shows up.
pub(super) fn wait_for_reminder(
    receiver: &mpsc::Receiver<ConfigSnapshot>,
    months: u8,
) -> ConfigSnapshot {
    let deadline = std::time::Instant::now() + Duration::from_secs(3);
    loop {
        let left = deadline.saturating_duration_since(std::time::Instant::now());
        let snapshot = receiver.recv_timeout(left).expect("outside edit reported");
        if snapshot.config.general.reminder_months == months {
            return snapshot;
        }
    }
}

#[test]
pub(super) fn own_writes_are_not_reported_as_outside_edits() {
    let temp = TempDir::new();
    let path = temp.path.join("config.toml");
    let manager = ConfigManager::open(path.clone());
    let (sender, receiver) = mpsc::channel();
    let callback_sender = sender.clone();
    manager
        .watch(move |snapshot| {
            let _ = callback_sender.send(snapshot);
        })
        .expect("watch");
    // A sentinel outside edit proves the watcher is live before the own-write check.
    fs::write(&path, "[general]\nreminder_months = 0\n").unwrap();
    wait_for_reminder(&receiver, 0);

    let mut general = manager.config().general;
    general.reminder_months = 6;
    manager.set_section("general", &general).expect("own save");
    assert!(
        receiver.recv_timeout(Duration::from_millis(500)).is_err(),
        "own atomic write must not fire an outside-edit callback"
    );

    std::thread::sleep(Duration::from_millis(50));
    fs::write(&path, "[general]\nreminder_months = 1\n").unwrap();
    let snapshot = wait_for_reminder(&receiver, 1);
    assert_eq!(snapshot.config.general.reminder_months, 1);

    let mut general = manager.config().general;
    general.reminder_months = 0;
    manager.set_section("general", &general).expect("own save");
    assert!(
        receiver.recv_timeout(Duration::from_millis(500)).is_err(),
        "own write after outside edit must stay silent"
    );
}

// Linux reports each opened file, so a read could cause the next read without end.
#[cfg(target_os = "linux")]
#[test]
pub(super) fn reading_the_settings_does_not_cause_the_next_read() {
    let temp = TempDir::new();
    let path = temp.path.join("config.toml");
    let manager = ConfigManager::open(path.clone());
    let (sender, receiver) = mpsc::channel();
    manager
        .watch(move |snapshot| {
            let _ = sender.send(snapshot);
        })
        .expect("watch");
    fs::write(&path, "[general]\nreminder_months = 0\n").unwrap();
    wait_for_reminder(&receiver, 0);

    let reads = Arc::new(AtomicU64::new(0));
    let counter = Arc::clone(&reads);
    let mut watcher = notify::recommended_watcher(move |event: notify::Result<notify::Event>| {
        if event.is_ok_and(|event| event.kind.is_access()) {
            counter.fetch_add(1, Ordering::Relaxed);
        }
    })
    .expect("watcher");
    watcher
        .watch(&temp.path, RecursiveMode::NonRecursive)
        .expect("watch");
    std::thread::sleep(Duration::from_secs(1));
    // The write above can be reported in two parts, so one more read is fine.
    let reads = reads.load(Ordering::Relaxed);
    assert!(reads <= 1, "{reads} reads in one second without a change");
}

#[test]
pub(super) fn removing_a_shortcut_in_the_app_removes_only_that_entry() {
    let temp = TempDir::new();
    let path = temp.path.join("config.toml");
    fs::write(
            &path,
            "# header\nversion = 1\n\n[shortcuts]\n# keep this note\n\"Ctrl+Alt+O\" = \"output next\"\n\"Ctrl+Alt+V\" = \"volume up\"\n\n[general]\nreminder_months = 3\n",
        )
        .unwrap();
    let manager = ConfigManager::open(path.clone());
    let mut shortcuts = manager.config().shortcuts;
    shortcuts.0.remove("Ctrl+Alt+O");
    manager.set_section("shortcuts", &shortcuts).expect("save");
    let saved = fs::read_to_string(&path).unwrap();
    assert!(!saved.contains("Ctrl+Alt+O"), "{saved}");
    assert!(saved.contains("\"Ctrl+Alt+V\" = \"volume up\""), "{saved}");
    assert!(saved.contains("# keep this note"), "{saved}");
    assert!(saved.contains("# header"), "{saved}");
    assert!(saved.contains("[general]\nreminder_months = 3"), "{saved}");
    let reloaded = ConfigManager::open(path).config().shortcuts;
    assert!(!reloaded.0.contains_key("Ctrl+Alt+O"));
    assert_eq!(
        reloaded.0.get("Ctrl+Alt+V").map(String::as_str),
        Some("volume up")
    );
}

#[test]
pub(super) fn adding_the_first_shortcut_creates_the_table_with_a_quoted_key() {
    let temp = TempDir::new();
    let path = temp.path.join("config.toml");
    fs::write(&path, "version = 1\n[general]\nreminder_months = 3\n").unwrap();
    let manager = ConfigManager::open(path.clone());
    let mut shortcuts = manager.config().shortcuts;
    shortcuts
        .0
        .insert("Ctrl+Alt+O".to_string(), "output next".to_string());
    manager.set_section("shortcuts", &shortcuts).expect("save");
    let saved = fs::read_to_string(&path).unwrap();
    assert!(saved.contains("[shortcuts]"), "{saved}");
    assert!(
        saved.contains("\"Ctrl+Alt+O\" = \"output next\""),
        "{saved}"
    );
    assert!(saved.contains("reminder_months = 3"), "{saved}");
    let reloaded = ConfigManager::open(path).snapshot();
    assert!(reloaded.error.is_none(), "{:?}", reloaded.error);
    assert_eq!(
        reloaded
            .config
            .shortcuts
            .0
            .get("Ctrl+Alt+O")
            .map(String::as_str),
        Some("output next")
    );
}

#[test]
pub(super) fn adding_a_shortcut_in_the_app_keeps_an_unseen_hand_added_entry() {
    let temp = TempDir::new();
    let path = temp.path.join("config.toml");
    fs::write(
            &path,
            "version = 1\n[shortcuts]\n\"Ctrl+Alt+O\" = \"output next\"\n\"Ctrl+Alt+V\" = \"volume up\"\n",
        )
        .unwrap();
    let manager = ConfigManager::open(path.clone());
    // Hand-added on disk, watcher has not reported it yet.
    fs::write(
            &path,
            "version = 1\n[shortcuts]\n\"Ctrl+Alt+O\" = \"output next\"\n\"Ctrl+Alt+V\" = \"volume up\"\n\"Ctrl+Alt+M\" = \"mute toggle\"\n",
        )
        .unwrap();
    let mut shortcuts = manager.config().shortcuts;
    shortcuts.0.remove("Ctrl+Alt+V");
    shortcuts
        .0
        .insert("Ctrl+Alt+B".to_string(), "toggle".to_string());
    manager.set_section("shortcuts", &shortcuts).expect("save");
    let saved = fs::read_to_string(&path).unwrap();
    assert!(
        saved.contains("\"Ctrl+Alt+M\" = \"mute toggle\""),
        "{saved}"
    );
    assert!(saved.contains("\"Ctrl+Alt+B\" = \"toggle\""), "{saved}");
    assert!(
        saved.contains("\"Ctrl+Alt+O\" = \"output next\""),
        "{saved}"
    );
    assert!(!saved.contains("Ctrl+Alt+V"), "{saved}");
    let reloaded = ConfigManager::open(path).config().shortcuts;
    assert_eq!(
        reloaded.0.keys().map(String::as_str).collect::<Vec<_>>(),
        vec!["Ctrl+Alt+B", "Ctrl+Alt+M", "Ctrl+Alt+O"]
    );
}
