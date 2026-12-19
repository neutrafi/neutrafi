use super::{parse_action_command, Action, Code, HotKey, Modifiers};

/// The grammar of a shortcut key combination.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct KeyCombo {
    pub(super) ctrl: bool,
    pub(super) alt: bool,
    pub(super) shift: bool,
    pub(super) super_key: bool,
    pub(super) key: Key,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Key {
    Letter(char),
    Digit(char),
    Function(u8),
    Up,
    Down,
    Left,
    Right,
    Space,
    Tab,
    Enter,
    Escape,
    Home,
    End,
    PageUp,
    PageDown,
    Insert,
    Delete,
    Backquote,
    Minus,
    Equal,
    BracketLeft,
    BracketRight,
    Backslash,
    Semicolon,
    Quote,
    Comma,
    Period,
    Slash,
    IntlBackslash,
}

impl Key {
    pub(super) fn label(self) -> String {
        match self {
            Self::Letter(key) => key.to_ascii_uppercase().to_string(),
            Self::Digit(key) => key.to_string(),
            Self::Function(number) => format!("F{number}"),
            Self::Up => "Up".to_string(),
            Self::Down => "Down".to_string(),
            Self::Left => "Left".to_string(),
            Self::Right => "Right".to_string(),
            Self::Space => "Space".to_string(),
            Self::Tab => "Tab".to_string(),
            Self::Enter => "Enter".to_string(),
            Self::Escape => "Escape".to_string(),
            Self::Home => "Home".to_string(),
            Self::End => "End".to_string(),
            Self::PageUp => "PageUp".to_string(),
            Self::PageDown => "PageDown".to_string(),
            Self::Insert => "Insert".to_string(),
            Self::Delete => "Delete".to_string(),
            Self::Backquote => "Backquote".to_string(),
            Self::Minus => "Minus".to_string(),
            Self::Equal => "Equal".to_string(),
            Self::BracketLeft => "BracketLeft".to_string(),
            Self::BracketRight => "BracketRight".to_string(),
            Self::Backslash => "Backslash".to_string(),
            Self::Semicolon => "Semicolon".to_string(),
            Self::Quote => "Quote".to_string(),
            Self::Comma => "Comma".to_string(),
            Self::Period => "Period".to_string(),
            Self::Slash => "Slash".to_string(),
            Self::IntlBackslash => "IntlBackslash".to_string(),
        }
    }

    pub(super) fn code(self) -> Code {
        match self {
            Self::Letter(key) => match key.to_ascii_uppercase() {
                'A' => Code::KeyA,
                'B' => Code::KeyB,
                'C' => Code::KeyC,
                'D' => Code::KeyD,
                'E' => Code::KeyE,
                'F' => Code::KeyF,
                'G' => Code::KeyG,
                'H' => Code::KeyH,
                'I' => Code::KeyI,
                'J' => Code::KeyJ,
                'K' => Code::KeyK,
                'L' => Code::KeyL,
                'M' => Code::KeyM,
                'N' => Code::KeyN,
                'O' => Code::KeyO,
                'P' => Code::KeyP,
                'Q' => Code::KeyQ,
                'R' => Code::KeyR,
                'S' => Code::KeyS,
                'T' => Code::KeyT,
                'U' => Code::KeyU,
                'V' => Code::KeyV,
                'W' => Code::KeyW,
                'X' => Code::KeyX,
                'Y' => Code::KeyY,
                'Z' => Code::KeyZ,
                _ => Code::KeyA,
            },
            Self::Digit(key) => match key {
                '0' => Code::Digit0,
                '1' => Code::Digit1,
                '2' => Code::Digit2,
                '3' => Code::Digit3,
                '4' => Code::Digit4,
                '5' => Code::Digit5,
                '6' => Code::Digit6,
                '7' => Code::Digit7,
                '8' => Code::Digit8,
                _ => Code::Digit9,
            },
            Self::Function(number) => match number {
                1 => Code::F1,
                2 => Code::F2,
                3 => Code::F3,
                4 => Code::F4,
                5 => Code::F5,
                6 => Code::F6,
                7 => Code::F7,
                8 => Code::F8,
                9 => Code::F9,
                10 => Code::F10,
                11 => Code::F11,
                12 => Code::F12,
                13 => Code::F13,
                14 => Code::F14,
                15 => Code::F15,
                16 => Code::F16,
                17 => Code::F17,
                18 => Code::F18,
                19 => Code::F19,
                20 => Code::F20,
                21 => Code::F21,
                22 => Code::F22,
                23 => Code::F23,
                _ => Code::F24,
            },
            Self::Up => Code::ArrowUp,
            Self::Down => Code::ArrowDown,
            Self::Left => Code::ArrowLeft,
            Self::Right => Code::ArrowRight,
            Self::Space => Code::Space,
            Self::Tab => Code::Tab,
            Self::Enter => Code::Enter,
            Self::Escape => Code::Escape,
            Self::Home => Code::Home,
            Self::End => Code::End,
            Self::PageUp => Code::PageUp,
            Self::PageDown => Code::PageDown,
            Self::Insert => Code::Insert,
            Self::Delete => Code::Delete,
            Self::Backquote => Code::Backquote,
            Self::Minus => Code::Minus,
            Self::Equal => Code::Equal,
            Self::BracketLeft => Code::BracketLeft,
            Self::BracketRight => Code::BracketRight,
            Self::Backslash => Code::Backslash,
            Self::Semicolon => Code::Semicolon,
            Self::Quote => Code::Quote,
            Self::Comma => Code::Comma,
            Self::Period => Code::Period,
            Self::Slash => Code::Slash,
            Self::IntlBackslash => Code::IntlBackslash,
        }
    }

    #[cfg(target_os = "linux")]
    pub(super) fn portal_keysym(self) -> String {
        match self {
            Self::Letter(key) => key.to_ascii_lowercase().to_string(),
            Self::Digit(key) => key.to_string(),
            Self::Function(number) => format!("F{number}"),
            Self::Up => "Up".to_string(),
            Self::Down => "Down".to_string(),
            Self::Left => "Left".to_string(),
            Self::Right => "Right".to_string(),
            Self::Space => "space".to_string(),
            Self::Tab => "Tab".to_string(),
            Self::Enter => "Return".to_string(),
            Self::Escape => "Escape".to_string(),
            Self::Home => "Home".to_string(),
            Self::End => "End".to_string(),
            Self::PageUp => "Prior".to_string(),
            Self::PageDown => "Next".to_string(),
            Self::Insert => "Insert".to_string(),
            Self::Delete => "Delete".to_string(),
            Self::Backquote => "grave".to_string(),
            Self::Minus => "minus".to_string(),
            Self::Equal => "equal".to_string(),
            Self::BracketLeft => "bracketleft".to_string(),
            Self::BracketRight => "bracketright".to_string(),
            Self::Backslash => "backslash".to_string(),
            Self::Semicolon => "semicolon".to_string(),
            Self::Quote => "apostrophe".to_string(),
            Self::Comma => "comma".to_string(),
            Self::Period => "period".to_string(),
            Self::Slash => "slash".to_string(),
            Self::IntlBackslash => "backslash".to_string(),
        }
    }
}

impl KeyCombo {
    pub fn canonical(&self) -> String {
        let mut parts = Vec::new();
        if self.ctrl {
            parts.push("Ctrl".to_string());
        }
        if self.alt {
            parts.push("Alt".to_string());
        }
        if self.shift {
            parts.push("Shift".to_string());
        }
        if self.super_key {
            parts.push("Super".to_string());
        }
        parts.push(self.key.label());
        parts.join("+")
    }

    pub(super) fn to_hotkey(self) -> HotKey {
        let mut modifiers = Modifiers::empty();
        if self.ctrl {
            modifiers |= Modifiers::CONTROL;
        }
        if self.alt {
            modifiers |= Modifiers::ALT;
        }
        if self.shift {
            modifiers |= Modifiers::SHIFT;
        }
        if self.super_key {
            modifiers |= Modifiers::META;
        }
        let modifiers = (!modifiers.is_empty()).then_some(modifiers);
        HotKey::new(modifiers, self.key.code())
    }

    #[cfg(target_os = "linux")]
    pub(super) fn portal_trigger(self) -> String {
        let mut parts = Vec::new();
        if self.ctrl {
            parts.push("CTRL".to_string());
        }
        if self.alt {
            parts.push("ALT".to_string());
        }
        if self.shift {
            parts.push("SHIFT".to_string());
        }
        if self.super_key {
            parts.push("LOGO".to_string());
        }
        parts.push(self.key.portal_keysym());
        parts.join("+")
    }
}

pub(super) fn registered_hotkey(key: &str) -> Result<HotKey, String> {
    Ok(parse_key(key)?.to_hotkey())
}

pub fn parse_key(input: &str) -> Result<KeyCombo, String> {
    let input = input.trim();
    if input.is_empty() {
        return Err("a shortcut needs keys".to_string());
    }
    let tokens: Vec<&str> = input.split('+').map(str::trim).collect();
    if tokens.iter().any(|token| token.is_empty()) {
        return Err(format!("`{input}` is not a key combination"));
    }
    let (key_token, modifiers) = tokens
        .split_last()
        .ok_or_else(|| "a shortcut needs keys".to_string())?;
    let key = parse_key_name(key_token)?;
    let mut combo = KeyCombo {
        ctrl: false,
        alt: false,
        shift: false,
        super_key: false,
        key,
    };
    for token in modifiers {
        let bit = match token.to_ascii_lowercase().as_str() {
            "ctrl" | "control" => &mut combo.ctrl,
            "alt" | "option" => &mut combo.alt,
            "shift" => &mut combo.shift,
            "super" | "cmd" | "command" | "win" | "meta" => &mut combo.super_key,
            _ => return Err(format!("`{token}` is not a modifier")),
        };
        if *bit {
            return Err(format!("`{token}` repeats a modifier"));
        }
        *bit = true;
    }
    // Shift alone would take capital letters away from every other app.
    let modified = combo.ctrl || combo.alt || combo.super_key;
    let function = match key {
        Key::Function(number) => combo.shift || number >= 13,
        _ => false,
    };
    if !modified && !function {
        return Err("a shortcut needs Ctrl, Alt or Super".to_string());
    }
    Ok(combo)
}

pub(super) fn parse_key_name(input: &str) -> Result<Key, String> {
    if input.chars().count() == 1 {
        let character = input.chars().next().unwrap_or_default();
        if character.is_ascii_alphabetic() {
            return Ok(Key::Letter(character));
        }
        if character.is_ascii_digit() {
            return Ok(Key::Digit(character));
        }
    }
    let lower = input.to_ascii_lowercase();
    if let Some(number) = lower
        .strip_prefix('f')
        .filter(|rest| !rest.is_empty() && rest.chars().all(|c| c.is_ascii_digit()))
    {
        let number: u8 = number
            .parse()
            .map_err(|_| format!("`{input}` is not a key"))?;
        if (1..=24).contains(&number) {
            return Ok(Key::Function(number));
        }
    }
    let key = match lower.as_str() {
        "up" | "arrowup" => Key::Up,
        "down" | "arrowdown" => Key::Down,
        "left" | "arrowleft" => Key::Left,
        "right" | "arrowright" => Key::Right,
        "space" | "spacebar" => Key::Space,
        "tab" => Key::Tab,
        "enter" | "return" => Key::Enter,
        "escape" | "esc" => Key::Escape,
        "home" => Key::Home,
        "end" => Key::End,
        "pageup" | "page_up" | "prior" => Key::PageUp,
        "pagedown" | "page_down" | "next" => Key::PageDown,
        "insert" | "ins" => Key::Insert,
        "delete" | "del" => Key::Delete,
        "backquote" | "grave" | "`" => Key::Backquote,
        "minus" | "-" => Key::Minus,
        "equal" | "=" => Key::Equal,
        "bracketleft" | "[" => Key::BracketLeft,
        "bracketright" | "]" => Key::BracketRight,
        "backslash" | "\\" => Key::Backslash,
        "semicolon" | ";" => Key::Semicolon,
        "quote" | "apostrophe" | "'" => Key::Quote,
        "comma" | "," => Key::Comma,
        "period" | "." => Key::Period,
        "slash" | "/" => Key::Slash,
        "intlbackslash" => Key::IntlBackslash,
        _ => return Err(format!("`{input}` is not a key")),
    };
    Ok(key)
}

/// Validate one `[shortcuts]` entry and return its canonical keys and action.
pub(crate) fn validate_entry(key: &str, command: &str) -> Result<(String, Action), String> {
    let combo = parse_key(key)?;
    let action = parse_action_command(command)?;
    action.validate()?;
    Ok((combo.canonical(), action))
}

#[cfg(target_os = "linux")]
pub(super) fn shortcut_id(key: &str) -> String {
    let mut id = String::from("nf-");
    for character in key.chars() {
        if character.is_ascii_alphanumeric() {
            id.push(character.to_ascii_lowercase());
        } else if !id.ends_with('-') {
            id.push('-');
        }
    }
    id.trim_end_matches('-').to_string()
}
