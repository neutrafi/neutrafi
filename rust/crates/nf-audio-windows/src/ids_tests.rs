use super::*;

const GUID: &str = "{b0a636dc-770c-42ba-b8e9-e86babf5c3f1}";

#[test]
fn render_guid_accepts_only_render_endpoint_ids() {
    let id = format!("{RENDER_ID_PREFIX}{GUID}");
    assert_eq!(render_guid(&id), Some(GUID));
    assert_eq!(
        render_guid("{0.0.1.00000000}.{b0a636dc-770c-42ba-b8e9-e86babf5c3f1}"),
        None
    );
    assert_eq!(render_guid(GUID), None);
}

#[test]
fn render_guid_refuses_path_tricks() {
    assert_eq!(render_guid(&format!("{RENDER_ID_PREFIX}..\\..\\Foo")), None);
    assert_eq!(
        render_guid(&format!(
            "{RENDER_ID_PREFIX}{{b0a636dc-770c-42ba-b8e9-e86babf5c3f}}"
        )),
        None
    );
    assert_eq!(
        render_guid(&format!(
            "{RENDER_ID_PREFIX}{{b0a636dc_770c-42ba-b8e9-e86babf5c3f1}}"
        )),
        None
    );
}

#[test]
fn fx_key_and_registration_keys_match_the_lab() {
    assert_eq!(
        fx_key(GUID),
        r"SOFTWARE\Microsoft\Windows\CurrentVersion\MMDevices\Audio\Render\{b0a636dc-770c-42ba-b8e9-e86babf5c3f1}\FxProperties"
    );
    assert_eq!(
        inproc_key(ENDPOINT_EFFECT_CLSID),
        r"SOFTWARE\Classes\CLSID\{6352742C-3C92-4D21-8B7A-0676F34A422B}\InprocServer32"
    );
    assert_eq!(
        apo_key(MODE_HOST_CLSID),
        r"SOFTWARE\Classes\AudioEngine\AudioProcessingObjects\{853FDDD6-BED3-4200-9ED8-086A16C79854}"
    );
}

#[test]
fn microphones_have_a_key_to_read_but_none_to_set_up() {
    let guid = "{b0a636dc-770c-42ba-b8e9-e86babf5c3f1}";
    let output = format!("{{0.0.0.00000000}}.{guid}");
    assert_eq!(endpoint_fx_key(&output), Some(fx_key(guid)));
    let microphone = format!("{{0.0.1.00000000}}.{guid}");
    assert_eq!(
        endpoint_fx_key(&microphone).as_deref(),
        Some(
            r"SOFTWARE\Microsoft\Windows\CurrentVersion\MMDevices\Audio\Capture\{b0a636dc-770c-42ba-b8e9-e86babf5c3f1}\FxProperties"
        )
    );
    assert_eq!(render_guid(&microphone), None);
    assert_eq!(endpoint_fx_key(r"{0.0.1.00000000}.{..\Render}"), None);
}

#[test]
fn effect_values_use_the_composite_and_mode_sets() {
    assert_eq!(
        effect_value(index::COMPOSITE_ENDPOINT),
        "{d04e05a6-594b-4fb6-a80d-01af5eed7d1d},15"
    );
    assert_eq!(
        mode_value(index::SINGLE_STREAM),
        "{d3993a3f-99c2-4402-b5ec-a92a0367664b},5"
    );
}

#[test]
fn paths_follow_the_data_and_install_layout() {
    let paths = EffectPaths::new(
        Path::new(r"C:\Program Files\Neutrafi"),
        Path::new(r"C:\ProgramData"),
        "0.1.0",
    );
    assert_eq!(
        paths.data_dir,
        Path::new(r"C:\ProgramData").join("Neutrafi").join("effect")
    );
    assert_eq!(paths.registered_file_name(), "NeutrafiEffect-0.1.0.dll");
    assert_eq!(
        paths.backup_file(GUID),
        paths
            .backup_dir()
            .join("b0a636dc-770c-42ba-b8e9-e86babf5c3f1.json")
    );
    assert_eq!(paths.log_file(), paths.logs_dir().join("setup.log"));
    assert_eq!(
        paths.dll_source(),
        Path::new(r"C:\Program Files\Neutrafi")
            .join("effect")
            .join("NeutrafiEffect.dll")
    );
}

#[test]
fn only_versioned_copies_are_named_for_cleanup() {
    assert!(is_versioned_copy("NeutrafiEffect-0.1.0.dll"));
    assert!(!is_versioned_copy("NeutrafiEffect.dll"));
    assert!(!is_versioned_copy("Other-0.1.0.dll"));
}

#[test]
fn endpoint_files_use_the_bare_lower_case_guid() {
    let data = Path::new(r"C:\ProgramData").join("Neutrafi").join("effect");
    assert_eq!(endpoint_key(GUID), "b0a636dc-770c-42ba-b8e9-e86babf5c3f1");
    assert_eq!(
        live_settings_path(&data, GUID),
        data.join("live")
            .join("b0a636dc-770c-42ba-b8e9-e86babf5c3f1.json")
    );
    assert_eq!(
        live_lock_path(&data, GUID),
        data.join("live")
            .join("b0a636dc-770c-42ba-b8e9-e86babf5c3f1.lock")
    );
    assert_eq!(effect_log_path(&data), data.join("logs").join("effect.log"));
    assert_eq!(
        effect_state_path(&data, GUID),
        data.join("state")
            .join("b0a636dc-770c-42ba-b8e9-e86babf5c3f1.json")
    );
    assert_eq!(effect_data_dir(Path::new(r"C:\ProgramData")), data);
}
