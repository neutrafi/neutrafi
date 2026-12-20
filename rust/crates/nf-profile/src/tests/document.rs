use super::*;
use serde_json::json;

#[test]
fn example_profile_fixture_is_valid_and_round_trips() {
    let profile = example_profile();
    assert_eq!(profile.schema_version, SCHEMA_VERSION);
    assert_eq!(profile.kind, PROFILE_KIND);
    assert_eq!(profile.latency_mode, LatencyMode::ZeroLatency);
    assert!(matches!(profile.correction, Correction::Headphone(_)));

    let json = profile.to_json_pretty().expect("serialize");
    let reparsed = Profile::from_json(&json).expect("reparse");
    assert_eq!(profile, reparsed);
}

#[test]
fn unknown_top_level_fields_are_preserved() {
    let mut value = example_json_value();
    value
        .as_object_mut()
        .unwrap()
        .insert("futureField".to_string(), json!({"answer": 42}));
    let profile = Profile::from_value(value).expect("profile");
    assert_eq!(
        profile.extra.get("futureField"),
        Some(&json!({"answer": 42}))
    );
    let json = profile.to_json().expect("serialize");
    assert!(json.contains("futureField"), "{json}");
    assert!(json.contains("\"answer\":42"), "{json}");
}

#[test]
fn newer_schema_is_rejected() {
    let mut value = example_json_value();
    value
        .as_object_mut()
        .unwrap()
        .insert("schemaVersion".to_string(), json!(2));
    let error = Profile::from_value(value).unwrap_err();
    assert!(matches!(
        error,
        ProfileError::UnsupportedSchemaVersion {
            found: 2,
            supported: 1
        }
    ));
}

#[test]
fn missing_schema_is_rejected() {
    let mut value = example_json_value();
    value.as_object_mut().unwrap().remove("schemaVersion");
    let error = Profile::from_value(value).unwrap_err();
    assert!(matches!(error, ProfileError::MissingSchemaVersion));
}

#[test]
fn older_schema_has_no_migration_yet() {
    let mut value = example_json_value();
    value
        .as_object_mut()
        .unwrap()
        .insert("schemaVersion".to_string(), json!(0));
    let error = Profile::from_value(value).unwrap_err();
    assert!(matches!(error, ProfileError::NoMigrationPath(0)));
    assert!(error.to_string().contains("no migration path"));
}

#[test]
fn migrate_json_is_current_and_idempotent() {
    let canonical = migrate_json(EXAMPLE).expect("migrate");
    let profile = Profile::from_json(&canonical).expect("reparse");
    assert_eq!(profile, example_profile());
}

#[test]
fn identity_fields_are_required() {
    let mut profile = example_profile();
    profile.id.clear();
    assert!(profile.validate().is_err());
    profile.id = "prf_x".to_string();
    profile.name = "  ".to_string();
    assert!(profile.validate().is_err());
    profile.name = "Profile".to_string();
    profile.kind = "neutrafi.notAProfile".to_string();
    assert!(profile.validate().is_err());
}

#[test]
fn output_binding_validation() {
    let mut profile = example_profile();
    profile.output.sample_rate = 0;
    assert!(matches!(
        profile.validate(),
        Err(ProfileError::InvalidSampleRate(0))
    ));
    profile.output.sample_rate = 48_000;
    profile.output.channel_map = vec!["L".into(), "L".into()];
    assert!(matches!(
        profile.validate(),
        Err(ProfileError::DuplicateChannelLabel(_))
    ));
    profile.output.channel_map = Vec::new();
    assert!(matches!(
        profile.validate(),
        Err(ProfileError::InvalidChannelCount(0))
    ));
}

#[test]
fn correction_caps_are_enforced() {
    let mut profile = example_profile();
    if let Correction::Headphone(correction) = &mut profile.correction {
        correction.bands[0].gain_db = MAX_HEADPHONE_CORRECTION_BOOST_DB + 0.1;
    }
    assert!(matches!(
        profile.validate(),
        Err(ProfileError::CorrectionBandGainOutOfRange { .. })
    ));

    let mut profile = example_profile();
    if let Correction::Headphone(correction) = &mut profile.correction {
        correction.bands[0].gain_db = MIN_HEADPHONE_CORRECTION_GAIN_DB - 0.1;
    }
    assert!(matches!(
        profile.validate(),
        Err(ProfileError::CorrectionBandGainOutOfRange { .. })
    ));
}

#[test]
fn correction_preamp_is_attenuation_only() {
    let mut profile = example_profile();
    if let Correction::Headphone(correction) = &mut profile.correction {
        correction.preamp_db = 1.0;
    }
    assert!(matches!(
        profile.validate(),
        Err(ProfileError::CorrectionPreampOutOfRange(1.0))
    ));
    if let Correction::Headphone(correction) = &mut profile.correction {
        correction.preamp_db = -48.0;
    }
    assert!(matches!(
        profile.validate(),
        Err(ProfileError::CorrectionPreampOutOfRange(-48.0))
    ));
}

#[test]
fn sha256_fields_are_checked() {
    let mut profile = example_profile();
    if let Correction::Headphone(correction) = &mut profile.correction {
        correction.file_sha256 = "not-a-hash".to_string();
    }
    assert!(matches!(
        profile.validate(),
        Err(ProfileError::InvalidSha256 {
            field: "fileSha256",
            ..
        })
    ));
}
