//! Summary text and calendar helpers.

use super::*;

#[test]
fn describe_correction_names_each_mode() {
    assert_eq!(describe_correction(&Correction::None), "none");
    for (fixture, label) in [
        ("synthetic-parametric.txt", "parametric"),
        ("synthetic-graphic.txt", "graphic"),
        ("synthetic-raw.csv", "response"),
    ] {
        let path = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../fixtures/headphones")
            .join(fixture);
        let correction = import_file(&path, "Model X").unwrap();
        let text = describe_correction(&Correction::Headphone(correction));
        assert!(
            text.starts_with(&format!(
                "headphone {label} `Model X` from {fixture} (preamp "
            )),
            "{text}"
        );
        assert!(text.ends_with(" dB)"), "{text}");
    }
}

#[test]
fn describe_room_correction_shows_profile_and_path() {
    let room = nf_profile::RoomRef {
        channel_delay_ms: Default::default(),
        profile_id: "room_1".to_string(),
        path: "rooms/main.json".to_string(),
        sha256: "0".repeat(64),
        bands: Vec::new(),
        preamp_db: 0.0,
        target: None,
        saved_targets: Vec::new(),
    };
    assert_eq!(
        describe_correction(&Correction::Room(room)),
        "room room_1 (rooms/main.json)"
    );
}

#[test]
fn civil_from_days_handles_negative_and_century_dates() {
    assert_eq!(civil_from_days(-1), (1969, 12, 31));
    assert_eq!(civil_from_days(10_957), (2000, 1, 1));
    assert_eq!(civil_from_days(11_016), (2000, 2, 29));
    assert_eq!(civil_from_days(11_017), (2000, 3, 1));
    assert_eq!(civil_from_days(-719_468), (0, 3, 1));
}
