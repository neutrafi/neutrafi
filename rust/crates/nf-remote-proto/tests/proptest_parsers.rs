//! Property tests for the NFRP JSON and OVS1 binary parsers.
//!
//! The LAN wire is a trust boundary: every parser must return `Ok` or a typed
//! error and never panic, loop or allocate without bound.

use nf_remote_proto::{Message, MicFrame};
use proptest::prelude::*;
use serde_json::{Map, Value};
use std::path::PathBuf;

fn env_cases(default: u32) -> u32 {
    std::env::var("PROPTEST_CASES")
        .ok()
        .and_then(|value| value.parse().ok())
        .unwrap_or(default)
}

fn fixture_texts() -> Vec<String> {
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../../docs/protocol/examples");
    let mut paths: Vec<PathBuf> = std::fs::read_dir(&dir)
        .expect("read protocol examples")
        .map(|entry| entry.expect("entry").path())
        .filter(|path| path.extension().is_some_and(|ext| ext == "json"))
        .collect();
    paths.sort();
    assert!(!paths.is_empty(), "no JSON fixtures in {dir:?}");
    paths
        .into_iter()
        .map(|path| std::fs::read_to_string(path).expect("read fixture"))
        .collect()
}

#[derive(Debug, Clone)]
enum TextMutation {
    Flip(usize, u8),
    Truncate(usize),
    Insert(usize, String),
    DuplicateLine(usize),
    DeleteLine(usize),
    Separator(usize, String),
}

fn text_mutation() -> impl Strategy<Value = TextMutation> {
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
                "]",
                "{",
                "}",
                "\"",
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

fn apply_text_mutation(text: String, mutation: &TextMutation) -> String {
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

#[derive(Debug, Clone)]
enum ByteMutation {
    Flip(usize, u8),
    Truncate(usize),
    Insert(usize, Vec<u8>),
    Delete(usize, usize),
    DuplicateRange(usize, usize),
}

fn byte_mutation() -> impl Strategy<Value = ByteMutation> {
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

fn apply_byte_mutations(seed: &[u8], mutations: &[ByteMutation]) -> Vec<u8> {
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

fn json_key() -> impl Strategy<Value = String> {
    prop_oneof![
        prop::sample::select(vec![
            "protocol",
            "version",
            "id",
            "type",
            "payload",
            "volume",
            "sampleRateHz",
            "frameSamples",
            "maxSeconds",
            "streamNo",
            "pcmBase64",
            "sha256",
            "sampleCount",
            "surveyId",
            "pointId",
            "actions",
            "data",
            "value",
            "metrics",
            "uncertainty",
        ])
        .prop_map(str::to_string),
        "[a-zA-Z_][a-zA-Z0-9_]{0,12}".prop_map(|value| value),
    ]
}

fn json_value(depth: u32) -> BoxedStrategy<Value> {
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
            prop::collection::vec((json_key(), json_value(depth - 1)), 0..=5)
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

fn mutate_json_value(value: &mut Value, seed: &[u8]) {
    let mut cursor = 0usize;
    mutate_json_value_at(value, seed, &mut cursor);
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
        8 => Value::Object(Map::new()),
        _ => Value::from("inf"),
    }
}

fn valid_frame() -> Vec<u8> {
    let frame = MicFrame {
        stream_no: 3,
        final_frame: false,
        first_sample: 96_000,
        captured_at_unix_ms: 1_784_764_800_000,
        samples: vec![0.0, 0.5, -0.25, 1.0],
    };
    let bytes = frame.encode();
    assert_eq!(&bytes[..8], &[b'O', b'V', b'S', b'1', 32, 0, 0, 0]);
    bytes
}

proptest! {
    #![proptest_config(ProptestConfig { cases: env_cases(64), ..ProptestConfig::default() })]

    #[test]
    fn message_parse_never_panics_on_arbitrary_bytes(bytes in prop::collection::vec(any::<u8>(), 0..600)) {
        let text = String::from_utf8_lossy(&bytes);
        let _ = Message::parse_json(&text);
    }

    #[test]
    fn message_parse_never_panics_on_random_json(value in json_value(3)) {
        let _ = Message::parse_json(&value.to_string());
    }

    #[test]
    fn message_parse_never_panics_on_mutated_fixture(
        sample in prop::sample::select(fixture_texts()),
        mutations in prop::collection::vec(text_mutation(), 0..=4),
    ) {
        let text = mutations.iter().fold(sample, |text, mutation| {
            apply_text_mutation(text, mutation)
        });
        let _ = Message::parse_json(&text);
    }

    #[test]
    fn message_parse_never_panics_on_mutated_fixture_fields(
        sample in prop::sample::select(fixture_texts()),
        seed in prop::collection::vec(any::<u8>(), 0..64),
    ) {
        let mut value: Value = serde_json::from_str(&sample).expect("fixture JSON");
        mutate_json_value(&mut value, &seed);
        let text = value.to_string();
        let _ = Message::parse_json(&text);
    }

    #[test]
    fn mic_frame_decode_never_panics_on_arbitrary_bytes(bytes in prop::collection::vec(any::<u8>(), 0..600)) {
        if let Ok(frame) = MicFrame::decode(&bytes) {
            let _ = frame.next_first_sample();
        }
    }

    #[test]
    fn mic_frame_decode_never_panics_on_mutated_frame(mutations in prop::collection::vec(byte_mutation(), 0..=4)) {
        let bytes = apply_byte_mutations(&valid_frame(), &mutations);
        if let Ok(frame) = MicFrame::decode(&bytes) {
            let _ = frame.next_first_sample();
        }
    }

    #[test]
    fn mic_frame_decode_never_panics_on_random_header_fields(
        stream_no in any::<u32>(),
        first_sample in any::<u64>(),
        captured_at_unix_ms in any::<i64>(),
        final_frame in any::<bool>(),
        samples in prop::collection::vec(any::<f32>(), 0..=16),
    ) {
        let frame = MicFrame {
            stream_no,
            final_frame,
            first_sample,
            captured_at_unix_ms,
            samples,
        };
        let bytes = frame.encode();
        if let Ok(decoded) = MicFrame::decode(&bytes) {
            let _ = decoded.next_first_sample();
        }
    }
}
