//! Shared property-test mutation strategies for the room parsers.

use proptest::prelude::*;
use serde_json::Value;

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
                "\t",
                "[",
                "\"",
                "\u{feff}",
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

#[derive(Debug, Clone)]
pub(crate) enum ByteMutation {
    Flip(usize, u8),
    Truncate(usize),
    Insert(usize, Vec<u8>),
    Delete(usize, usize),
    DuplicateRange(usize, usize),
}

pub(crate) fn byte_mutation() -> impl Strategy<Value = ByteMutation> {
    prop_oneof![
        (any::<usize>(), any::<u8>()).prop_map(|(at, byte)| ByteMutation::Flip(at, byte)),
        any::<usize>().prop_map(ByteMutation::Truncate),
        (any::<usize>(), prop::collection::vec(any::<u8>(), 0..=8))
            .prop_map(|(at, bytes)| ByteMutation::Insert(at, bytes)),
        (any::<usize>(), 1usize..=16).prop_map(|(at, count)| ByteMutation::Delete(at, count)),
        (any::<usize>(), 1usize..=16)
            .prop_map(|(at, count)| ByteMutation::DuplicateRange(at, count)),
    ]
}

pub(crate) fn apply_byte_mutations(seed: &[u8], mutations: &[ByteMutation]) -> Vec<u8> {
    let mut bytes = seed.to_vec();
    for mutation in mutations {
        match mutation {
            ByteMutation::Flip(at, byte) => {
                if !bytes.is_empty() {
                    let index = at % bytes.len();
                    bytes[index] ^= byte;
                }
            }
            ByteMutation::Truncate(at) => {
                let cut = at % (bytes.len() + 1);
                bytes.truncate(cut);
            }
            ByteMutation::Insert(at, extra) => {
                let index = at % (bytes.len() + 1);
                bytes.splice(index..index, extra.iter().copied());
            }
            ByteMutation::Delete(at, count) => {
                if !bytes.is_empty() {
                    let start = at % bytes.len();
                    let end = (start + count).min(bytes.len());
                    bytes.drain(start..end);
                }
            }
            ByteMutation::DuplicateRange(at, count) => {
                if !bytes.is_empty() {
                    let start = at % bytes.len();
                    let end = (start + count).min(bytes.len());
                    let copy = bytes[start..end].to_vec();
                    bytes.extend_from_slice(&copy);
                }
            }
        }
    }
    bytes
}

pub(crate) fn mutated_bytes(seed: impl Into<Vec<u8>>) -> impl Strategy<Value = Vec<u8>> {
    let seed = seed.into();
    prop::collection::vec(byte_mutation(), 0..=4)
        .prop_map(move |mutations| apply_byte_mutations(&seed, &mutations))
}

fn env_json_key() -> impl Strategy<Value = String> {
    prop_oneof![
        prop::sample::select(vec![
            "schemaVersion",
            "kind",
            "id",
            "device",
            "mic",
            "measurements",
            "positions",
            "target",
            "filter",
            "verification",
            "entries",
            "modelId",
            "approved",
            "points",
            "db",
            "hz",
        ])
        .prop_map(str::to_string),
        "[a-zA-Z_][a-zA-Z0-9_]{0,12}".prop_map(|value| value),
    ]
}

pub(crate) fn json_value(depth: u32) -> BoxedStrategy<Value> {
    if depth == 0 {
        prop_oneof![
            Just(Value::Null),
            any::<bool>().prop_map(Value::Bool),
            any::<i64>().prop_map(Value::from),
            any::<f64>()
                .prop_filter("finite", |value| value.is_finite())
                .prop_map(Value::from),
            "[a-zA-Z0-9 _./:-]{0,40}".prop_map(Value::String),
        ]
        .boxed()
    } else {
        prop_oneof![
            json_value(0),
            prop::collection::vec(json_value(depth - 1), 0..=4).prop_map(Value::Array),
            prop::collection::vec((env_json_key(), json_value(depth - 1)), 0..=5)
                .prop_map(|entries| Value::Object(entries.into_iter().collect())),
        ]
        .boxed()
    }
}

fn next_byte(seed: &[u8], cursor: &mut usize) -> u8 {
    let byte = seed.get(*cursor).copied().unwrap_or(0);
    *cursor += 1;
    byte
}

fn leaf_value(selector: u8) -> Value {
    match selector % 10 {
        0 => Value::Null,
        1 => Value::Bool(true),
        2 => Value::Bool(false),
        3 => Value::from(-1_i64),
        4 => Value::from(1e308_f64),
        5 => Value::from(f64::MIN_POSITIVE),
        6 => Value::from("NaN"),
        7 => Value::Array(Vec::new()),
        8 => Value::Object(serde_json::Map::new()),
        _ => Value::from("inf"),
    }
}

fn mutate_json_value_at(value: &mut Value, seed: &[u8], cursor: &mut usize) {
    match value {
        Value::Object(map) if !map.is_empty() => {
            let keys: Vec<String> = map.keys().cloned().collect();
            let key = keys[usize::from(next_byte(seed, cursor)) % keys.len()].clone();
            match next_byte(seed, cursor) % 5 {
                0 => {
                    map.remove(&key);
                }
                1 => {
                    map.insert(key, Value::String("changed".to_string()));
                }
                _ => {
                    if next_byte(seed, cursor).is_multiple_of(2) {
                        map.insert(key.clone(), leaf_value(next_byte(seed, cursor)));
                    } else if let Some(entry) = map.get_mut(&key) {
                        mutate_json_value_at(entry, seed, cursor);
                    }
                }
            }
        }
        Value::Array(items) if !items.is_empty() => {
            let index = usize::from(next_byte(seed, cursor)) % items.len();
            if next_byte(seed, cursor).is_multiple_of(4) {
                items.remove(index);
            } else {
                mutate_json_value_at(&mut items[index], seed, cursor);
            }
        }
        _ => {
            *value = leaf_value(next_byte(seed, cursor));
        }
    }
}

pub(crate) fn mutate_json_value(value: &mut Value, seed: &[u8]) {
    let mut cursor = 0usize;
    mutate_json_value_at(value, seed, &mut cursor);
}
