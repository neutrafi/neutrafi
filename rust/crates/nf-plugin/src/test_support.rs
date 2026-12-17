//! Shared property-test mutation strategies for the plugin JSON parsers.

use proptest::prelude::*;

pub(crate) fn env_cases(default: u32) -> u32 {
    std::env::var("PROPTEST_CASES")
        .ok()
        .and_then(|value| value.parse().ok())
        .unwrap_or(default)
}

#[derive(Debug, Clone)]
pub(crate) enum TextMutation {
    Flip(usize, u8),
    Truncate(usize),
    Insert(usize, String),
    DuplicateLine(usize),
    DeleteLine(usize),
    Separator(usize, String),
}

pub(crate) fn text_mutation() -> impl Strategy<Value = TextMutation> {
    prop_oneof![
        (any::<usize>(), any::<u8>()).prop_map(|(at, byte)| TextMutation::Flip(at, byte)),
        any::<usize>().prop_map(TextMutation::Truncate),
        (
            any::<usize>(),
            prop::sample::select(vec![
                "NaN",
                "inf",
                "-inf",
                "1e309",
                "999999999999",
                "\n",
                " ",
                ",",
                ";",
                "[",
                "\"",
                "null",
                "\\u0000",
            ]),
        )
            .prop_map(|(at, token)| TextMutation::Insert(at, token.to_string())),
        any::<usize>().prop_map(TextMutation::DuplicateLine),
        any::<usize>().prop_map(TextMutation::DeleteLine),
        (
            any::<usize>(),
            prop::sample::select(vec![",", ";", "\t", " ", "\u{00a0}", "|"]),
        )
            .prop_map(|(at, separator)| TextMutation::Separator(at, separator.to_string())),
    ]
}

pub(crate) fn apply_text_mutation(text: String, mutation: &TextMutation) -> String {
    match mutation {
        TextMutation::Flip(at, byte) => {
            let mut bytes = text.into_bytes();
            if !bytes.is_empty() {
                let index = at % bytes.len();
                bytes[index] ^= byte;
            }
            String::from_utf8_lossy(&bytes).into_owned()
        }
        TextMutation::Truncate(at) => {
            let bytes = text.into_bytes();
            let cut = at % (bytes.len() + 1);
            String::from_utf8_lossy(&bytes[..cut]).into_owned()
        }
        TextMutation::Insert(at, token) => {
            let mut bytes = text.into_bytes();
            let index = at % (bytes.len() + 1);
            bytes.splice(index..index, token.bytes());
            String::from_utf8_lossy(&bytes).into_owned()
        }
        TextMutation::DuplicateLine(at) => {
            let mut lines: Vec<&str> = text.lines().collect();
            if lines.is_empty() {
                return text;
            }
            let index = at % lines.len();
            let duplicate = lines[index];
            lines.insert(index, duplicate);
            let mut out = lines.join("\n");
            out.push('\n');
            out
        }
        TextMutation::DeleteLine(at) => {
            let mut lines: Vec<&str> = text.lines().collect();
            if lines.is_empty() {
                return text;
            }
            let index = at % lines.len();
            lines.remove(index);
            lines.join("\n")
        }
        TextMutation::Separator(at, separator) => {
            let separators = text
                .chars()
                .filter(|ch| matches!(ch, ',' | ';' | '\t' | ' '))
                .count();
            if separators == 0 {
                return text;
            }
            let target = at % separators;
            let mut result = String::with_capacity(text.len() + separator.len());
            let mut ordinal = 0;
            for ch in text.chars() {
                if matches!(ch, ',' | ';' | '\t' | ' ') {
                    if ordinal == target {
                        result.push_str(separator);
                    } else {
                        result.push(ch);
                    }
                    ordinal += 1;
                } else {
                    result.push(ch);
                }
            }
            result
        }
    }
}

pub(crate) fn mutated_text(sample: impl Into<String>) -> impl Strategy<Value = String> {
    let sample = sample.into();
    prop::collection::vec(text_mutation(), 0..=4).prop_map(move |mutations| {
        mutations.iter().fold(sample.clone(), |text, mutation| {
            apply_text_mutation(text, mutation)
        })
    })
}
