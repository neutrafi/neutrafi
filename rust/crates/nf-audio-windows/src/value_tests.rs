use super::*;

#[test]
fn binary_round_trips_through_json_as_hex() {
    let value = RegValue {
        name: "{x},7".into(),
        data: RegData::Binary(vec![0x0b, 0x00, 0xff]),
    };
    let json = serde_json::to_string(&value).expect("serialize");
    assert!(json.contains("\"0b00ff\""), "{json}");
    let back: RegValue = serde_json::from_str(&json).expect("deserialize");
    assert_eq!(back, value);
}

#[test]
fn binary_rejects_bad_hex() {
    assert!(serde_json::from_str::<RegValue>(
        r#"{"name":"a","data":{"kind":"Binary","data":"0g"}}"#
    )
    .is_err());
    assert!(serde_json::from_str::<RegValue>(
        r#"{"name":"a","data":{"kind":"Binary","data":"abc"}}"#
    )
    .is_err());
}

#[test]
fn names_effect_ignores_empty_lists_and_blank_entries() {
    assert!(!RegValue::multi("a", &[]).names_effect());
    assert!(!RegValue::multi("a", &[" "]).names_effect());
    assert!(RegValue::multi("a", &["{6352742C-3C92-4D21-8B7A-0676F34A422B}"]).names_effect());
    assert!(RegValue::string("a", "{x}").names_effect());
    assert!(!RegValue::string("a", "").names_effect());
    assert!(!RegValue::dword("a", 1).names_effect());
}

#[test]
fn find_ignores_case() {
    let values = [RegValue::dword("{ABC},1", 1)];
    assert!(find(&values, "{abc},1").is_some());
    assert!(find(&values, "{abc},2").is_none());
}
