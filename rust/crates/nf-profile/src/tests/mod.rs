mod correction;
mod document;
mod room;

use super::*;
use nf_eq::{Channel, FilterKind};
use nf_test_support::{apply_text_mutation, env_cases, TextMutation};
use proptest::prelude::*;
use serde_json::Value;

const EXAMPLE: &str = include_str!("../../../../fixtures/profiles/example-profile.json");

const INSERT_TOKENS: &[&str] = &[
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
];

fn text_mutation() -> impl Strategy<Value = TextMutation> {
    nf_test_support::text_mutation(INSERT_TOKENS)
}

fn mutated_text(sample: &str) -> impl Strategy<Value = String> {
    let sample = sample.to_string();
    prop::collection::vec(text_mutation(), 0..=4).prop_map(move |mutations| {
        mutations.iter().fold(sample.clone(), |text, mutation| {
            apply_text_mutation(text, mutation)
        })
    })
}

fn json_key() -> impl Strategy<Value = String> {
    prop_oneof![
        prop::sample::select(vec![
            "schemaVersion",
            "kind",
            "id",
            "name",
            "output",
            "correction",
            "eq",
            "safety",
            "provenance",
            "bands",
            "points",
            "target",
            "savedTargets",
            "custom",
            "userEq",
            "mode",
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
        8 => Value::Object(serde_json::Map::new()),
        _ => Value::from("inf"),
    }
}

fn example_profile() -> Profile {
    Profile::from_json(EXAMPLE).expect("example profile")
}

fn example_json_value() -> Value {
    serde_json::from_str(EXAMPLE).expect("example JSON")
}

proptest! {
    #![proptest_config(ProptestConfig { cases: env_cases(64), ..ProptestConfig::default() })]

    #[test]
    fn from_json_never_panics_on_arbitrary_bytes(bytes in prop::collection::vec(any::<u8>(), 0..400)) {
        let text = String::from_utf8_lossy(&bytes);
        let _ = Profile::from_json(&text);
        let _ = migrate_json(&text);
    }

    #[test]
    fn from_json_never_panics_on_random_json(value in json_value(3)) {
        let text = value.to_string();
        let _ = Profile::from_json(&text);
        let _ = Profile::from_value(value);
        let _ = migrate_json(&text);
    }

    #[test]
    fn from_json_never_panics_on_mutated_example(text in mutated_text(EXAMPLE)) {
        let _ = Profile::from_json(&text);
        let _ = migrate_json(&text);
    }

    #[test]
    fn from_value_never_panics_on_mutated_example_fields(seed in prop::collection::vec(any::<u8>(), 0..64)) {
        let mut value: Value = serde_json::from_str(EXAMPLE).expect("example JSON");
        mutate_json_value(&mut value, &seed);
        let text = value.to_string();
        let _ = Profile::from_value(value);
        let _ = Profile::from_json(&text);
        let _ = migrate_json(&text);
    }
}
