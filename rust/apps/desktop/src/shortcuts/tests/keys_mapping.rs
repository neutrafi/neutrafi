//! Key labels, Code and portal names for every key the grammar accepts, and
//! the alias table of `parse_key_name`.

use super::super::*;

#[test]
fn every_key_has_its_label_and_hotkey_code() {
    let table: [(Key, &str, Code); 19] = [
        (Key::Letter('q'), "Q", Code::KeyQ),
        (Key::Digit('7'), "7", Code::Digit7),
        (Key::Function(24), "F24", Code::F24),
        (Key::Function(1), "F1", Code::F1),
        (Key::Up, "Up", Code::ArrowUp),
        (Key::PageDown, "PageDown", Code::PageDown),
        (Key::Backquote, "Backquote", Code::Backquote),
        (Key::Equal, "Equal", Code::Equal),
        (Key::Quote, "Quote", Code::Quote),
        (Key::Comma, "Comma", Code::Comma),
        (Key::Period, "Period", Code::Period),
        (Key::Slash, "Slash", Code::Slash),
        (Key::IntlBackslash, "IntlBackslash", Code::IntlBackslash),
        (Key::Semicolon, "Semicolon", Code::Semicolon),
        (Key::BracketRight, "BracketRight", Code::BracketRight),
        (Key::Home, "Home", Code::Home),
        (Key::Insert, "Insert", Code::Insert),
        (Key::Delete, "Delete", Code::Delete),
        (Key::Escape, "Escape", Code::Escape),
    ];
    for (key, label, code) in table {
        assert_eq!(key.label(), label, "{key:?}");
        assert_eq!(key.code(), code, "{key:?}");
    }
    assert_eq!(Key::Letter('z').code(), Code::KeyZ);
}

#[test]
fn function_keys_map_one_to_one_up_to_f24() {
    for number in 1..=24_u8 {
        let code = Key::Function(number).code();
        let expected = format!("F{number}");
        assert_eq!(Key::Function(number).label(), expected);
        assert_eq!(format!("{code:?}"), expected, "F{number}");
    }
}

#[test]
fn named_key_aliases_resolve_to_one_key() {
    let table = [
        ("arrowleft", Key::Left),
        ("ArrowRight", Key::Right),
        ("arrowdown", Key::Down),
        ("spacebar", Key::Space),
        ("return", Key::Enter),
        ("esc", Key::Escape),
        ("end", Key::End),
        ("page_down", Key::PageDown),
        ("next", Key::PageDown),
        ("ins", Key::Insert),
        ("del", Key::Delete),
        ("`", Key::Backquote),
        ("grave", Key::Backquote),
        ("=", Key::Equal),
        ("[", Key::BracketLeft),
        ("]", Key::BracketRight),
        ("\\", Key::Backslash),
        ("'", Key::Quote),
        ("apostrophe", Key::Quote),
        (",", Key::Comma),
        (".", Key::Period),
        ("/", Key::Slash),
        ("intlbackslash", Key::IntlBackslash),
    ];
    for (name, key) in table {
        assert_eq!(parse_key_name(name), Ok(key), "{name}");
    }
    assert!(parse_key_name("F0").is_err());
    assert_eq!(parse_key_name("F25"), Err("`F25` is not a key".to_string()));
    assert_eq!(parse_key_name(""), Err("`` is not a key".to_string()));
}

#[test]
fn canonical_names_list_modifiers_in_fixed_order() {
    let combo = parse_key("win+alt+shift+ctrl+f5").unwrap();
    assert_eq!(combo.canonical(), "Ctrl+Alt+Shift+Super+F5");
    let combo = parse_key("cmd+period").unwrap();
    assert_eq!(combo.canonical(), "Super+Period");
}

#[cfg(target_os = "linux")]
#[test]
fn portal_keysyms_follow_xkb_names() {
    let table = [
        (Key::Letter('Q'), "q"),
        (Key::Digit('0'), "0"),
        (Key::Function(12), "F12"),
        (Key::Space, "space"),
        (Key::Enter, "Return"),
        (Key::PageUp, "Prior"),
        (Key::PageDown, "Next"),
        (Key::Backquote, "grave"),
        (Key::Quote, "apostrophe"),
        (Key::BracketLeft, "bracketleft"),
        (Key::IntlBackslash, "backslash"),
        (Key::Minus, "minus"),
        (Key::Up, "Up"),
    ];
    for (key, keysym) in table {
        assert_eq!(key.portal_keysym(), keysym, "{key:?}");
    }
}

#[cfg(target_os = "linux")]
#[test]
fn portal_trigger_and_shortcut_id_use_stable_names() {
    let combo = parse_key("super+alt+ctrl+shift+,").unwrap();
    assert_eq!(combo.portal_trigger(), "CTRL+ALT+SHIFT+LOGO+comma");
    assert_eq!(
        shortcut_id(&combo.canonical()),
        "nf-ctrl-alt-shift-super-comma"
    );
    assert_eq!(shortcut_id("Ctrl+"), "nf-ctrl");
    assert_eq!(shortcut_id("++Alt++F2"), "nf-alt-f2");
}
