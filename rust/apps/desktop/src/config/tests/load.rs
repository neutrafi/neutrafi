use super::*;

#[test]
pub(super) fn startup_diagnostics_reads_log_level_and_reports_bad_values() {
    let dir = std::env::temp_dir().join(format!("neutrafi-startup-{}", std::process::id()));
    fs::create_dir_all(&dir).expect("create test dir");
    let path = dir.join("config.toml");
    fs::write(&path, "[diagnostics]\nlog_level = \"debug\"\n").expect("write");
    assert_eq!(
        startup_diagnostics(&path).expect("valid").log_level,
        LogLevel::Debug
    );
    fs::write(&path, "[diagnostics]\nlog_level = \"trace\"\n").expect("write");
    assert!(startup_diagnostics(&path).is_err());
    assert_eq!(
        startup_diagnostics(&dir.join("missing.toml")).expect("missing is fine"),
        DiagnosticsConfig::default()
    );
    let _ = fs::remove_dir_all(&dir);
}

#[test]
pub(super) fn path_uses_absolute_xdg_then_home_and_env_override() {
    let env = |values: &[(&str, &str)]| {
        let values: Vec<(String, String)> = values
            .iter()
            .map(|(key, value)| (key.to_string(), value.to_string()))
            .collect();
        move |key: &str| {
            values
                .iter()
                .find(|(name, _)| name == key)
                .map(|(_, value)| value.clone())
        }
    };
    #[cfg(not(windows))]
    {
        let xdg = config_path_from(&env(&[
            ("XDG_CONFIG_HOME", "/tmp/cfg"),
            ("HOME", "/home/tester"),
        ]));
        assert_eq!(xdg, PathBuf::from("/tmp/cfg/neutrafi/config.toml"));
        // Bug 5: relative XDG_CONFIG_HOME is ignored per the XDG spec.
        let relative = config_path_from(&env(&[
            ("XDG_CONFIG_HOME", "relative/cfg"),
            ("HOME", "/home/tester"),
        ]));
        assert_eq!(
            relative,
            PathBuf::from("/home/tester/.config/neutrafi/config.toml")
        );
        let home = config_path_from(&env(&[("HOME", "/home/tester")]));
        assert_eq!(
            home,
            PathBuf::from("/home/tester/.config/neutrafi/config.toml")
        );
    }
    #[cfg(windows)]
    {
        let appdata = config_path_from(&env(&[("APPDATA", r"C:\Users\tester\AppData\Roaming")]));
        assert_eq!(
            appdata,
            PathBuf::from(r"C:\Users\tester\AppData\Roaming")
                .join("neutrafi")
                .join("config.toml")
        );
    }
    let override_path = config_path_from(&env(&[("NEUTRAFI_CONFIG", "/tmp/custom.toml")]));
    assert_eq!(override_path, PathBuf::from("/tmp/custom.toml"));
}

#[test]
pub(super) fn missing_file_gets_defaults_and_a_commented_template() {
    let temp = TempDir::new();
    let path = temp.path.join("neutrafi").join("config.toml");
    let manager = ConfigManager::open(path.clone());
    let snapshot = manager.snapshot();
    assert_eq!(snapshot.config, UserConfig::default());
    assert!(snapshot.error.is_none());
    assert!(snapshot.warnings.is_empty());
    let text = fs::read_to_string(&path).expect("template created");
    assert!(text.contains("# Neutrafi user preferences"));
    assert!(text.contains("transparency = 70"));
}

#[test]
pub(super) fn missing_keys_mean_defaults() {
    let temp = TempDir::new();
    let path = temp.path.join("config.toml");
    fs::write(&path, "[appearance]\ntheme = \"dark\"\n").unwrap();
    let snapshot = ConfigManager::open(path).snapshot();
    assert!(snapshot.error.is_none());
    assert_eq!(snapshot.config.appearance.theme, Theme::Dark);
    assert_eq!(snapshot.config.appearance.transparency, 70);
    assert_eq!(snapshot.config.general.reminder_months, 3);
    assert!(snapshot.config.outputs.follow_system_output);
    assert!(snapshot.config.volume_keys.enabled);
    assert_eq!(snapshot.config.apps.duck_level, 35);
}

#[test]
pub(super) fn hud_osd_defaults_on_and_round_trips() {
    let temp = TempDir::new();
    let path = temp.path.join("config.toml");
    fs::write(&path, "version = 1\n[hud]\nosd = false\n").unwrap();
    let manager = ConfigManager::open(path.clone());
    assert!(!manager.config().hud.osd);
    manager
        .set_section("hud", &serde_json::json!({ "osd": true }))
        .expect("save");
    let saved = fs::read_to_string(&path).unwrap();
    assert!(saved.contains("[hud]\nosd = true"), "{saved}");
    assert!(ConfigManager::open(path).config().hud.osd);
    assert!(UserConfig::default().hud.osd);
}

#[test]
pub(super) fn window_section_defaults_round_trips_and_warns_on_bad_values() {
    let temp = TempDir::new();
    let path = temp.path.join("config.toml");
    fs::write(
        &path,
        "version = 1\n[window]\ntitle_bar = \"system\"\nbuttons = \"left\"\n",
    )
    .unwrap();
    let manager = ConfigManager::open(path.clone());
    let snapshot = manager.snapshot();
    assert!(snapshot.error.is_none(), "{:?}", snapshot.error);
    assert_eq!(snapshot.config.window.title_bar, TitleBarMode::System);
    assert_eq!(snapshot.config.window.buttons, WindowButtons::Left);

    let mut window = manager.config().window;
    window.title_bar = TitleBarMode::Neutrafi;
    window.buttons = WindowButtons::Right;
    manager.set_section("window", &window).expect("save");
    let saved = fs::read_to_string(&path).unwrap();
    assert!(saved.contains("[window]"));
    assert!(saved.contains("title_bar = \"neutrafi\""), "{saved}");
    assert!(saved.contains("buttons = \"right\""), "{saved}");
    let reloaded = ConfigManager::open(path.clone()).snapshot();
    assert_eq!(reloaded.config.window.title_bar, TitleBarMode::Neutrafi);
    assert_eq!(reloaded.config.window.buttons, WindowButtons::Right);

    for (text, key, needle) in [
        (
            "version = 1\n[window]\ntitle_bar = \"native\"\n",
            "window.title_bar",
            "neutrafi",
        ),
        (
            "version = 1\n[window]\nbuttons = \"middle\"\n",
            "window.buttons",
            "auto",
        ),
    ] {
        fs::write(&path, text).unwrap();
        let snapshot = ConfigManager::open(path.clone()).snapshot();
        let error = snapshot.error.expect("bad window value");
        assert_eq!(error.code, "config.invalid");
        assert_eq!(error.key.as_deref(), Some(key));
        assert_eq!(error.line, Some(3));
        assert!(error.message.contains(needle), "{}", error.message);
    }
}

#[test]
pub(super) fn remote_enabled_defaults_off_and_round_trips() {
    let temp = TempDir::new();
    let path = temp.path.join("config.toml");
    let manager = ConfigManager::open(path.clone());
    assert!(!manager.config().remote.enabled);
    let text = fs::read_to_string(&path).unwrap();
    assert!(
            text.contains(
                "[remote]\n# Start Remote with the app and reopen the local-network port.\nenabled = false"
            ),
            "{text}"
        );

    manager
        .set_section("remote", &RemoteConfig { enabled: true })
        .expect("save");
    let saved = fs::read_to_string(&path).unwrap();
    assert!(
            saved.contains(
                "[remote]\n# Start Remote with the app and reopen the local-network port.\nenabled = true"
            ),
            "{saved}"
        );
    let reloaded = ConfigManager::open(path).snapshot();
    assert!(reloaded.error.is_none(), "{:?}", reloaded.error);
    assert!(reloaded.config.remote.enabled);
}

#[test]
pub(super) fn invalid_file_keeps_last_good_and_is_never_overwritten() {
    let temp = TempDir::new();
    let path = temp.path.join("config.toml");
    fs::write(&path, "[appearance]\ntheme = \"dark\"\n").unwrap();
    let manager = ConfigManager::open(path.clone());
    assert_eq!(manager.config().appearance.theme, Theme::Dark);

    let broken = "[appearance\ntheme = \"light\"\n";
    fs::write(&path, broken).unwrap();
    let snapshot = manager.reload_external().expect("problem reported");
    assert_eq!(snapshot.error.as_ref().unwrap().code, "config.syntax");
    assert!(snapshot.error.as_ref().unwrap().line.is_some());
    assert_eq!(manager.config().appearance.theme, Theme::Dark);

    let mut appearance = manager.config().appearance;
    appearance.theme = Theme::Light;
    let error = manager
        .set_section("appearance", &appearance)
        .expect_err("writes are refused while invalid");
    assert_eq!(error.code, "config.invalid");
    assert_eq!(fs::read_to_string(&path).unwrap(), broken);
}

#[test]
pub(super) fn range_error_reports_line_key_and_plain_message() {
    let temp = TempDir::new();
    let path = temp.path.join("config.toml");
    fs::write(
        &path,
        "version = 1\n[appearance]\ntheme = \"dark\"\ncontrast = 120\n",
    )
    .unwrap();
    let snapshot = ConfigManager::open(path).snapshot();
    let error = snapshot.error.expect("range error");
    assert_eq!(error.code, "config.invalid");
    assert_eq!(error.key.as_deref(), Some("appearance.contrast"));
    assert_eq!(error.line, Some(4));
    assert!(error.message.contains("Line 4, `contrast = 120`:"));
    assert!(error.message.contains("between 0 and 100"));
}

#[test]
pub(super) fn wrong_type_reports_line_and_key() {
    let temp = TempDir::new();
    let path = temp.path.join("config.toml");
    fs::write(&path, "[apps]\nduck_level = \"loud\"\n").unwrap();
    let snapshot = ConfigManager::open(path).snapshot();
    let error = snapshot.error.expect("type error");
    assert_eq!(error.code, "config.type");
    assert_eq!(error.key.as_deref(), Some("apps.duck_level"));
    assert_eq!(error.line, Some(2));
}

#[test]
pub(super) fn unknown_keys_warn_but_do_not_fail() {
    let temp = TempDir::new();
    let path = temp.path.join("config.toml");
    fs::write(&path, "[appearance]\ntheme = \"dark\"\nfuture = true\n").unwrap();
    let snapshot = ConfigManager::open(path).snapshot();
    assert!(snapshot.error.is_none());
    assert_eq!(snapshot.config.appearance.theme, Theme::Dark);
    assert_eq!(snapshot.warnings.len(), 1);
    assert_eq!(snapshot.warnings[0].code, "config.unknown");
    assert_eq!(
        snapshot.warnings[0].key.as_deref(),
        Some("appearance.future")
    );
    assert_eq!(snapshot.warnings[0].line, Some(3));
}

#[test]
pub(super) fn excluded_apps_round_trip_and_validate() {
    let temp = TempDir::new();
    let path = temp.path.join("config.toml");
    let manager = ConfigManager::open(path.clone());
    let mut apps = manager.config().apps;
    apps.excluded_apps.push(ExcludedApp {
        name: "REAPER".to_string(),
        identifier: "com.cockos.reaper".to_string(),
    });
    manager.set_section("apps", &apps).expect("save");
    let reloaded = ConfigManager::open(path.clone()).snapshot();
    assert_eq!(
        reloaded.config.apps.excluded_apps,
        vec![ExcludedApp {
            name: "REAPER".to_string(),
            identifier: "com.cockos.reaper".to_string(),
        }]
    );
    assert!(fs::read_to_string(&path)
        .unwrap()
        .contains("name = \"REAPER\""));

    fs::write(
        &path,
        "[[apps.excluded_apps]]\nname = \"REAPER\"\nidentifier = \"com.cockos.reaper\"\n",
    )
    .unwrap();
    let array_of_tables = ConfigManager::open(path.clone()).snapshot();
    assert!(array_of_tables.error.is_none());
    assert_eq!(array_of_tables.config.apps.excluded_apps.len(), 1);

    fs::write(
        &path,
        "[apps]\nexcluded_apps = [{ name = \"Bad\", identifier = \" leading\" }]\n",
    )
    .unwrap();
    let error = ConfigManager::open(path)
        .snapshot()
        .error
        .expect("invalid identifier");
    assert_eq!(
        error.key.as_deref(),
        Some("apps.excluded_apps[0].identifier")
    );
}

#[test]
pub(super) fn a_reordered_priority_list_keeps_each_id_with_its_output() {
    let temp = TempDir::new();
    let path = temp.path.join("config.toml");
    for text in [
        "[outputs]\npriority = [{ name = \"HDMI\", id = \"out-hdmi\" }, { name = \"Desk Speakers\" }]\n",
        "[[outputs.priority]]\nname = \"HDMI\"\nid = \"out-hdmi\"\n[[outputs.priority]]\nname = \"Desk Speakers\"\n",
    ] {
        fs::write(&path, text).unwrap();
        let manager = ConfigManager::open(path.clone());
        let mut outputs = manager.config().outputs;
        outputs.priority.reverse();
        manager.set_section("outputs", &outputs).expect("save");
        let saved = ConfigManager::open(path.clone()).config().outputs.priority;
        assert_eq!(saved, outputs.priority);
    }
}

#[test]
pub(super) fn priority_round_trip_and_validate() {
    let temp = TempDir::new();
    let path = temp.path.join("config.toml");
    let manager = ConfigManager::open(path.clone());
    let mut outputs = manager.config().outputs;
    outputs.fallback = FallbackPolicy::Priority;
    outputs.priority.push(PriorityOutput {
        name: "Desk Speakers".to_string(),
        id: Some("dev-desk".to_string()),
    });
    outputs.priority.push(PriorityOutput {
        name: "Built-in".to_string(),
        id: None,
    });
    manager.set_section("outputs", &outputs).expect("save");
    let saved = fs::read_to_string(&path).unwrap();
    assert!(saved.contains("name = \"Desk Speakers\""), "{saved}");
    assert!(saved.contains("id = \"dev-desk\""), "{saved}");
    let reloaded = ConfigManager::open(path.clone()).snapshot();
    assert_eq!(reloaded.config.outputs.fallback, FallbackPolicy::Priority);
    assert_eq!(
        reloaded.config.outputs.priority,
        vec![
            PriorityOutput {
                name: "Desk Speakers".to_string(),
                id: Some("dev-desk".to_string()),
            },
            PriorityOutput {
                name: "Built-in".to_string(),
                id: None,
            },
        ]
    );

    fs::write(
            &path,
            "[outputs]\npriority = [{ name = \"Desk Speakers\" }, { name = \"HDMI\", id = \"out-hdmi\" }]\n",
        )
        .unwrap();
    let inline = ConfigManager::open(path.clone()).snapshot();
    assert!(inline.error.is_none());
    assert_eq!(inline.config.outputs.priority.len(), 2);
    assert_eq!(inline.config.outputs.priority[0].id, None);
    assert_eq!(
        inline.config.outputs.priority[1].id.as_deref(),
        Some("out-hdmi")
    );
    assert!(inline.warnings.is_empty(), "{:?}", inline.warnings);

    fs::write(
        &path,
        "[[outputs.priority]]\nname = \"Desk Speakers\"\nid = \"dev-desk\"\n",
    )
    .unwrap();
    let manager = ConfigManager::open(path.clone());
    let mut outputs = manager.config().outputs;
    outputs.priority[0].name = "Desk Speakers 2".to_string();
    manager.set_section("outputs", &outputs).expect("aot save");
    let saved = fs::read_to_string(&path).unwrap();
    assert!(saved.contains("[[outputs.priority]]"), "{saved}");
    assert!(saved.contains("name = \"Desk Speakers 2\""), "{saved}");

    fs::write(&path, "[[outputs.priority]]\nname = \"  \"\n").unwrap();
    let error = ConfigManager::open(path.clone())
        .snapshot()
        .error
        .expect("invalid name");
    assert_eq!(error.key.as_deref(), Some("outputs.priority.name"));

    fs::write(
        &path,
        "[outputs]\npriority = [{ name = \"Desk\", id = \"\" }]\n",
    )
    .unwrap();
    let error = ConfigManager::open(path)
        .snapshot()
        .error
        .expect("invalid id");
    assert_eq!(error.key.as_deref(), Some("outputs.priority[0].id"));
}

#[test]
pub(super) fn pinned_and_hidden_apps_round_trip_and_identifiers_allow_platform_names() {
    let temp = TempDir::new();
    let path = temp.path.join("config.toml");
    let manager = ConfigManager::open(path.clone());
    let mut apps = manager.config().apps;
    apps.pinned_apps.push(ExcludedApp {
        name: "Spotify".to_string(),
        identifier: "spotify.exe".to_string(),
    });
    apps.hidden_apps.push(ExcludedApp {
        name: "Some App".to_string(),
        identifier: "Some App.exe".to_string(),
    });
    apps.excluded_apps.push(ExcludedApp {
        name: "Firefox".to_string(),
        identifier: "firefox".to_string(),
    });
    manager.set_section("apps", &apps).expect("save");
    let reloaded = ConfigManager::open(path.clone()).snapshot();
    assert!(reloaded.error.is_none(), "{:?}", reloaded.error);
    assert_eq!(reloaded.config.apps.pinned_apps, apps.pinned_apps);
    assert_eq!(reloaded.config.apps.hidden_apps, apps.hidden_apps);
    assert_eq!(reloaded.config.apps.excluded_apps, apps.excluded_apps);
    let saved = fs::read_to_string(&path).unwrap();
    assert!(saved.contains("pinned_apps"), "{saved}");
    assert!(saved.contains("hidden_apps"), "{saved}");

    for invalid in ["", " lead", "trail "] {
        let text =
            format!("[apps]\nhidden_apps = [{{ name = \"Bad\", identifier = \"{invalid}\" }}]\n");
        fs::write(&path, text).unwrap();
        let snapshot = ConfigManager::open(path.clone()).snapshot();
        let error = snapshot.error.expect("control character or space");
        assert_eq!(error.key.as_deref(), Some("apps.hidden_apps[0].identifier"));
    }
    assert!(validate_app_identifier("bad\u{7}id").is_err());
    fs::write(
        &path,
        format!(
            "[apps]\nexcluded_apps = [{{ name = \"Bad\", identifier = \"{}\" }}]\n",
            "a".repeat(257)
        ),
    )
    .unwrap();
    assert!(ConfigManager::open(path).snapshot().error.is_some());
}

#[test]
pub(super) fn shortcuts_load_normalised_and_bad_lines_name_the_line() {
    let temp = TempDir::new();
    let path = temp.path.join("config.toml");
    fs::write(
            &path,
            "version = 1\n[shortcuts]\n\"ctrl+alt+o\" = \"output next\"\n\"Ctrl+Alt+1\" = \"output set 'Desk Speakers'\"\n",
        )
        .unwrap();
    let manager = ConfigManager::open(path.clone());
    let snapshot = manager.snapshot();
    assert!(snapshot.error.is_none(), "{:?}", snapshot.error);
    assert!(snapshot.warnings.is_empty(), "{:?}", snapshot.warnings);
    assert_eq!(
        snapshot
            .config
            .shortcuts
            .0
            .get("Ctrl+Alt+O")
            .map(String::as_str),
        Some("output next")
    );
    assert_eq!(
        snapshot
            .config
            .shortcuts
            .0
            .get("Ctrl+Alt+1")
            .map(String::as_str),
        Some("output set 'Desk Speakers'")
    );

    for (text, line, needle) in [
            (
                "version = 1\n[shortcuts]\n\"Ctrl+Alt+O\" = \"status\"\n",
                3,
                "not a shortcut action",
            ),
            (
                "version = 1\n[shortcuts]\n\"Ctrl+Alt+Hyper\" = \"output next\"\n",
                3,
                "not a shortcut key",
            ),
            (
                "version = 1\n[shortcuts]\n\"Ctrl+Alt+O\" = \"output next\"\n\"ctrl+alt+o\" = \"volume up\"\n",
                4,
                "same shortcut",
            ),
        ] {
            fs::write(&path, text).unwrap();
            let snapshot = ConfigManager::open(path.clone()).snapshot();
            let error = snapshot.error.unwrap_or_else(|| panic!("{text:?}"));
            assert_eq!(error.code, "config.invalid");
            assert_eq!(error.line, Some(line), "{text:?}: {}", error.message);
            assert!(error.message.contains(needle), "{}", error.message);
        }
}

#[test]
pub(super) fn every_key_validates_ranges_and_enums() {
    let cases = [
        ("[appearance]\ntheme = \"neon\"\n", "appearance.theme"),
        ("[appearance]\naccent = \"blue\"\n", "appearance.accent"),
        (
            "[appearance]\ntransparency = 101\n",
            "appearance.transparency",
        ),
        ("[appearance]\ndensity = \"tiny\"\n", "appearance.density"),
        (
            "[general]\nreminder_months = 2\n",
            "general.reminder_months",
        ),
        ("[outputs]\nfallback = \"loud\"\n", "outputs.fallback"),
        ("[apps]\nduck_level = -1\n", "apps.duck_level"),
        ("version = 2\n", "version"),
    ];
    let temp = TempDir::new();
    for (index, (text, key)) in cases.iter().enumerate() {
        let path = temp.path.join(format!("case-{index}.toml"));
        fs::write(&path, text).unwrap();
        let error = ConfigManager::open(path)
            .snapshot()
            .error
            .unwrap_or_else(|| panic!("expected error for {text:?}"));
        assert_eq!(error.key.as_deref(), Some(*key), "case {text:?}");
        assert!(error.line.is_some(), "case {text:?} needs a line");
    }
}
