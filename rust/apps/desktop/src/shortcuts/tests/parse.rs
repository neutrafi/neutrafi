use super::super::*;

#[test]
fn keys_accept_aliases_and_canonical_names() {
    let cases = [
        ("ctrl+arrowup", "Ctrl+Up"),
        ("ctrl+esc", "Ctrl+Escape"),
        ("ctrl+ins", "Ctrl+Insert"),
        ("ctrl+del", "Ctrl+Delete"),
        ("ctrl+spacebar", "Ctrl+Space"),
        ("ctrl+return", "Ctrl+Enter"),
        ("ctrl+prior", "Ctrl+PageUp"),
        ("ctrl+page_down", "Ctrl+PageDown"),
        ("ctrl+`", "Ctrl+Backquote"),
        ("ctrl+grave", "Ctrl+Backquote"),
        ("ctrl+=", "Ctrl+Equal"),
        ("ctrl+[", "Ctrl+BracketLeft"),
        ("ctrl+]", "Ctrl+BracketRight"),
        ("ctrl+\\", "Ctrl+Backslash"),
        ("ctrl+;", "Ctrl+Semicolon"),
        ("ctrl+'", "Ctrl+Quote"),
        ("ctrl+apostrophe", "Ctrl+Quote"),
        ("ctrl+,", "Ctrl+Comma"),
        ("ctrl+.", "Ctrl+Period"),
        ("ctrl+/", "Ctrl+Slash"),
        ("ctrl+intlbackslash", "Ctrl+IntlBackslash"),
        ("ctrl+9", "Ctrl+9"),
        ("ctrl+b", "Ctrl+B"),
        ("option+x", "Alt+X"),
        ("win+x", "Super+X"),
        ("command+x", "Super+X"),
        ("alt+ctrl+x", "Ctrl+Alt+X"),
        ("shift+ctrl+f12", "Ctrl+Shift+F12"),
        ("f24", "F24"),
    ];
    for (input, canonical) in cases {
        assert_eq!(parse_key(input).unwrap().canonical(), canonical, "{input}");
    }
}

#[test]
fn key_errors_name_the_bad_token() {
    let cases = [
        ("Ctrl+Ctrl+A", "`Ctrl` repeats a modifier"),
        ("Hyper+A", "`Hyper` is not a modifier"),
        ("Ctrl+", "`Ctrl+` is not a key combination"),
        ("Ctrl+ab", "`ab` is not a key"),
        ("Ctrl+Ö", "`Ö` is not a key"),
        ("Ctrl+F0", "`F0` is not a key"),
        ("Ctrl+F25", "`F25` is not a key"),
        ("Ctrl+F99999999999", "`F99999999999` is not a key"),
        ("F12", "a shortcut needs Ctrl, Alt or Super"),
        ("Shift+A", "a shortcut needs Ctrl, Alt or Super"),
        ("   ", "a shortcut needs keys"),
    ];
    for (input, message) in cases {
        assert_eq!(parse_key(input).unwrap_err(), message, "{input}");
    }
}

#[test]
fn shift_function_keys_are_allowed_without_other_modifiers() {
    assert_eq!(parse_key("shift+f12").unwrap().canonical(), "Shift+F12");
    assert_eq!(parse_key("f13").unwrap().canonical(), "F13");
}

#[test]
fn registered_hotkey_maps_modifiers_and_codes() {
    assert_eq!(
        registered_hotkey("Ctrl+Alt+A").unwrap(),
        HotKey::new(Some(Modifiers::CONTROL | Modifiers::ALT), Code::KeyA)
    );
    assert_eq!(
        registered_hotkey("F13").unwrap(),
        HotKey::new(None, Code::F13)
    );
    assert_eq!(
        registered_hotkey("Super+Shift+9").unwrap(),
        HotKey::new(Some(Modifiers::META | Modifiers::SHIFT), Code::Digit9)
    );
    assert!(registered_hotkey("A").is_err());
}

#[test]
fn validate_entry_returns_canonical_keys_and_action() {
    let (keys, action) = validate_entry("ctrl+alt+o", "output next").unwrap();
    assert_eq!(keys, "Ctrl+Alt+O");
    assert_eq!(action, Action::OutputNext);
    assert!(validate_entry("A", "output next").is_err());
    assert!(validate_entry("Ctrl+A", "status --json").is_err());
    let error = validate_entry("Ctrl+A", "volume set 150").unwrap_err();
    assert!(error.contains("150"), "{error}");
}

#[cfg(target_os = "linux")]
#[test]
fn shortcut_ids_are_stable_and_portal_triggers_use_portal_names() {
    assert_eq!(shortcut_id("Ctrl+Alt+O"), "nf-ctrl-alt-o");
    assert_eq!(shortcut_id("Ctrl+Alt+Minus"), "nf-ctrl-alt-minus");
    assert_eq!(shortcut_id("Ctrl++"), "nf-ctrl");
    let combo = parse_key("ctrl+alt+shift+meta+pageup").unwrap();
    assert_eq!(combo.portal_trigger(), "CTRL+ALT+SHIFT+LOGO+Prior");
    assert_eq!(parse_key("ctrl+a").unwrap().portal_trigger(), "CTRL+a");
    assert_eq!(
        parse_key("ctrl+space").unwrap().portal_trigger(),
        "CTRL+space"
    );
}
