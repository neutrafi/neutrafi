#[cfg(target_os = "linux")]
mod bind_errors;
mod parse;
#[cfg(target_os = "linux")]
mod portal_retry;
#[cfg(target_os = "linux")]
mod portal_worker;
mod state;
use super::*;

#[test]
pub(super) fn keys_normalise_and_accept_aliases() {
    assert_eq!(parse_key("ctrl+alt+o").unwrap().canonical(), "Ctrl+Alt+O");
    assert_eq!(
        parse_key("Control+Option+Cmd+P").unwrap().canonical(),
        "Ctrl+Alt+Super+P"
    );
    assert_eq!(
        parse_key("meta+shift+page_up").unwrap().canonical(),
        "Shift+Super+PageUp"
    );
    assert_eq!(parse_key("F13").unwrap().canonical(), "F13");
    assert_eq!(parse_key("ctrl+F24").unwrap().canonical(), "Ctrl+F24");
    assert_eq!(parse_key("shift+f5").unwrap().canonical(), "Shift+F5");
    assert_eq!(
        parse_key("Ctrl+Alt+-").unwrap().canonical(),
        "Ctrl+Alt+Minus"
    );
    assert_eq!(
        parse_key("Ctrl+Alt+Minus").unwrap().canonical(),
        "Ctrl+Alt+Minus"
    );
    assert_eq!(parse_key("Ctrl+Alt+A").unwrap().canonical(), "Ctrl+Alt+A");
    assert_eq!(parse_key("Ctrl+Alt+0").unwrap().canonical(), "Ctrl+Alt+0");
}

#[test]
pub(super) fn keys_need_a_modifier_and_a_known_name() {
    for text in [
        "A",
        "Shift+A",
        "Shift+Home",
        "F1",
        "Ctrl",
        "Ctrl+Alt",
        "Ctrl+Alt+Hyper",
        "Ctrl+Alt+ctrl+O",
        "Ctrl++O",
        "",
    ] {
        assert!(parse_key(text).is_err(), "{text}");
    }
}

#[cfg(target_os = "linux")]
#[test]
pub(super) fn desktop_file_quotes_the_program() {
    let text = portal::desktop_file("/opt/My $App/100%/neutrafi");
    assert!(
        text.contains("\nExec=\"/opt/My \\\\$App/100%%/neutrafi\"\n"),
        "{text}"
    );
    assert!(text.contains("\nNoDisplay=true\n"), "{text}");
}

#[test]
pub(super) fn hotkey_diff_registers_only_what_changed() {
    let desired = |action| Desired {
        command: "output next".to_string(),
        action: Some(action),
    };
    let mut registered = BTreeMap::new();
    registered.insert("Ctrl+Alt+O".to_string(), Action::OutputNext);
    registered.insert("Ctrl+Alt+V".to_string(), Action::VolumeUp { step: None });
    let mut wanted = BTreeMap::new();
    wanted.insert("Ctrl+Alt+O".to_string(), desired(Action::OutputNext));
    wanted.insert(
        "Ctrl+Alt+V".to_string(),
        desired(Action::VolumeDown { step: None }),
    );
    wanted.insert("Ctrl+Alt+M".to_string(), desired(Action::MuteToggle));
    let diff = hotkey_diff(&registered, &wanted);
    assert_eq!(diff.remove, vec!["Ctrl+Alt+V"]);
    assert_eq!(diff.add, vec!["Ctrl+Alt+M", "Ctrl+Alt+V"]);
    assert!(!diff.add.contains(&"Ctrl+Alt+O".to_string()));
}
mod hotkeys_errors;
mod keys_mapping;
