//! Schema migration of JSON documents through the public API: version gates,
//! the same-version move of tagged correction bands out of the user EQ, and
//! the rules that leave untagged or non-parametric documents untouched.

use nf_profile::{migrate_json, migrate_value, ProfileError, SCHEMA_VERSION};
use serde_json::{json, Value};

fn tagged(frequency: f64) -> Value {
    json!({"enabled": true, "kind": "peaking", "frequencyHz": frequency,
           "gainDb": -2.0, "q": 2.0, "channel": "both", "correction": true})
}

fn user(frequency: f64) -> Value {
    json!({"enabled": true, "kind": "peaking", "frequencyHz": frequency,
           "gainDb": 1.0, "q": 1.0, "channel": "both"})
}

fn document(mode: &str, kind: &str, user_bands: Vec<Value>, user_preamp: f64) -> Value {
    json!({
        "schemaVersion": SCHEMA_VERSION,
        "correction": {"mode": mode, "kind": kind, "preampDb": 0.0, "bands": []},
        "eq": {"userEq": {
            "preampDb": user_preamp,
            "graphic": {"bandsDb": [0.0, 0.0]},
            "parametric": {"bands": user_bands}
        }}
    })
}

#[test]
fn documents_from_a_newer_build_are_refused() {
    let mut value = json!({"schemaVersion": SCHEMA_VERSION + 1});
    assert!(matches!(
        migrate_value(&mut value, SCHEMA_VERSION + 1),
        Err(ProfileError::UnsupportedSchemaVersion { found, supported })
            if found == SCHEMA_VERSION + 1 && supported == SCHEMA_VERSION
    ));
}

#[test]
fn versions_without_a_migration_step_are_refused() {
    let mut value = json!({"schemaVersion": 0});
    assert!(matches!(
        migrate_value(&mut value, 0),
        Err(ProfileError::NoMigrationPath(0))
    ));
}

#[test]
fn a_non_object_document_cannot_be_stamped_with_a_version() {
    let mut value = json!([1, 2, 3]);
    assert!(matches!(
        migrate_value(&mut value, SCHEMA_VERSION),
        Err(ProfileError::InvalidKind(_))
    ));
}

#[test]
fn tagged_room_bands_move_to_the_correction_and_user_bands_stay() {
    let mut value = document(
        "room",
        "parametric",
        vec![tagged(120.0), user(2_000.0)],
        0.0,
    );
    migrate_value(&mut value, SCHEMA_VERSION).unwrap();
    let moved = &value["correction"]["bands"];
    assert_eq!(moved.as_array().unwrap().len(), 1);
    assert_eq!(moved[0]["frequencyHz"], json!(120.0));
    assert!(moved[0].get("correction").is_none(), "tag is stripped");
    let kept = &value["eq"]["userEq"]["parametric"]["bands"];
    assert_eq!(kept.as_array().unwrap(), &vec![user(2_000.0)]);
    // Untagged user bands remain, so the preamp is not moved.
    assert_eq!(value["eq"]["userEq"]["preampDb"], json!(0.0));
    assert_eq!(value["correction"].get("preampDb"), Some(&json!(0.0)));
}

#[test]
fn a_mirrored_preamp_moves_with_the_only_bands_that_were_tagged() {
    let mut value = document("headphone", "parametric", vec![tagged(300.0)], -2.5);
    migrate_value(&mut value, SCHEMA_VERSION).unwrap();
    assert_eq!(value["correction"]["preampDb"], json!(-2.5));
    assert_eq!(value["eq"]["userEq"]["preampDb"], json!(0.0));
    assert!(value["eq"]["userEq"]["parametric"]["bands"]
        .as_array()
        .unwrap()
        .is_empty());
}

#[test]
fn a_flat_preamp_that_is_not_mirrored_stays_when_the_graphic_is_not_flat() {
    let mut value = document("room", "parametric", vec![tagged(300.0)], -2.5);
    value["eq"]["userEq"]["graphic"]["bandsDb"] = json!([0.0, 1.5]);
    migrate_value(&mut value, SCHEMA_VERSION).unwrap();
    assert_eq!(value["eq"]["userEq"]["preampDb"], json!(-2.5));
    assert_eq!(value["correction"]["bands"].as_array().unwrap().len(), 1);
}

#[test]
fn documents_that_do_not_match_the_migration_pattern_are_left_alone() {
    let cases = [
        document("none", "parametric", vec![tagged(120.0)], 0.0),
        document("headphone", "graphic", vec![tagged(120.0)], 0.0),
        document("room", "parametric", vec![user(120.0)], 0.0),
    ];
    for original in cases {
        let mut value = original.clone();
        migrate_value(&mut value, SCHEMA_VERSION).unwrap();
        assert_eq!(value["eq"], original["eq"]);
        assert_eq!(
            value["correction"]["bands"],
            original["correction"]["bands"]
        );
    }
}

#[test]
fn every_tag_spelling_marks_a_band_as_correction() {
    let spellings = [
        json!({"correction": true}),
        json!({"source": "Room"}),
        json!({"origin": " headphone "}),
        json!({"tag": "correction.stage"}),
        json!({"correctionSource": "CORRECTION"}),
    ];
    for tag in spellings {
        let mut band = user(500.0);
        band.as_object_mut()
            .unwrap()
            .extend(tag.as_object().unwrap().clone());
        let mut value = document("room", "parametric", vec![band], 0.0);
        migrate_value(&mut value, SCHEMA_VERSION).unwrap();
        assert_eq!(
            value["correction"]["bands"].as_array().unwrap().len(),
            1,
            "{tag}"
        );
    }
    let mut untagged = user(500.0);
    untagged
        .as_object_mut()
        .unwrap()
        .insert("source".into(), json!("user"));
    untagged
        .as_object_mut()
        .unwrap()
        .insert("correction".into(), json!(false));
    let mut value = document(
        "room",
        "parametric",
        vec![untagged, json!("not an object")],
        0.0,
    );
    migrate_value(&mut value, SCHEMA_VERSION).unwrap();
    assert_eq!(value["correction"]["bands"].as_array().unwrap().len(), 0);
    assert_eq!(
        value["eq"]["userEq"]["parametric"]["bands"]
            .as_array()
            .unwrap()
            .len(),
        2
    );
}

#[test]
fn json_entry_point_needs_a_version_and_valid_json() {
    assert!(matches!(
        migrate_json("{}"),
        Err(ProfileError::MissingSchemaVersion)
    ));
    assert!(matches!(
        migrate_json("{not json"),
        Err(ProfileError::Json(_))
    ));
}
