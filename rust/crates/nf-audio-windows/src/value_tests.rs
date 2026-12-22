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
    // A list without its last terminator still names the maker's effect.
    let raw = |bytes: &[u8]| RegValue {
        name: "a".into(),
        data: decode(7, bytes),
    };
    assert!(raw(&utf16("{x}\0")).names_effect());
    assert!(!raw(&[]).names_effect());
}

#[test]
fn find_ignores_case() {
    let values = [RegValue::dword("{ABC},1", 1)];
    assert!(find(&values, "{abc},1").is_some());
    assert!(find(&values, "{abc},2").is_none());
}

/// Bytes of UTF-16 text as the registry stores it.
fn utf16(text: &str) -> Vec<u8> {
    text.encode_utf16().flat_map(u16::to_le_bytes).collect()
}

#[test]
fn registry_data_is_written_back_with_the_same_kind_and_bytes() {
    let cases: [(&str, u32, Vec<u8>); 14] = [
        ("string", 1, utf16("{A}\0")),
        ("expand string", 2, utf16("%SystemRoot%\0")),
        ("list", 7, utf16("{A}\0{B}\0\0")),
        ("dword", 4, vec![1, 0, 0, 0]),
        ("qword", 11, vec![1, 0, 0, 0, 0, 0, 0, 0]),
        ("binary", 3, vec![0x0b, 0]),
        ("string without a terminator", 1, utf16("{A}")),
        ("string of zero bytes", 1, Vec::new()),
        ("string with a second terminator", 1, utf16("{A}\0\0")),
        ("list without its last terminator", 7, utf16("{A}\0")),
        ("list of one terminator", 7, utf16("\0")),
        ("list with text after its end", 7, utf16("{A}\0\0{B}\0\0")),
        ("dword of the wrong size", 4, vec![1, 0]),
        ("value without a kind", 0, vec![7]),
    ];
    for (name, kind, bytes) in cases {
        let data = decode(kind, &bytes);
        // The backup keeps the value as JSON between setup and remove.
        let json = serde_json::to_string(&data).expect("json");
        let back: RegData = serde_json::from_str(&json).expect("parse");
        assert_eq!(encode(&back), Some((kind, bytes)), "{name}");
    }
}
