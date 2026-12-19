use super::*;
use nf_eq::ParametricBand;
use nf_target::room::RoomTarget;
use serde_json::{json, Value};

#[test]
fn room_reference_must_be_relative_and_safe() {
    let mut profile = example_profile();
    profile.correction = Correction::Room(RoomRef {
        channel_delay_ms: Default::default(),
        profile_id: "rm_1".to_string(),
        path: "/absolute/profile.json".to_string(),
        sha256: "a".repeat(64),
        bands: Vec::new(),
        preamp_db: 0.0,
        target: None,
        saved_targets: Vec::new(),
    });
    assert!(matches!(
        profile.validate(),
        Err(ProfileError::AbsoluteRoomPath(_))
    ));

    profile.correction = Correction::Room(RoomRef {
        channel_delay_ms: Default::default(),
        profile_id: "rm_1".to_string(),
        path: "../escape/profile.json".to_string(),
        sha256: "a".repeat(64),
        bands: Vec::new(),
        preamp_db: 0.0,
        target: None,
        saved_targets: Vec::new(),
    });
    assert!(matches!(
        profile.validate(),
        Err(ProfileError::EscapingRoomPath(_))
    ));

    profile.correction = Correction::Room(RoomRef {
        channel_delay_ms: Default::default(),
        profile_id: "rm_1".to_string(),
        path: "room/profile.json".to_string(),
        sha256: "a".repeat(64),
        bands: Vec::new(),
        preamp_db: 0.0,
        target: None,
        saved_targets: Vec::new(),
    });
    assert!(profile.validate().is_ok());
}

fn legacy_room_profile(tagged: bool) -> Profile {
    let mut value: Value = serde_json::from_str(EXAMPLE).expect("fixture");
    value["correction"] = json!({
        "mode": "room",
        "profileId": "rm_legacy",
        "path": "room/rm_legacy/profile.json",
        "sha256": "a".repeat(64)
    });
    value["eq"]["userEq"]["preampDb"] = json!(-4.0);
    let mut band = json!({
        "enabled": true,
        "kind": "peaking",
        "frequencyHz": 80.0,
        "gainDb": -3.0,
        "q": 2.0,
        "channel": "both"
    });
    if tagged {
        band["source"] = json!("room");
    }
    value["eq"]["userEq"]["parametric"]["bands"] = json!([band]);
    Profile::from_value(value).expect("legacy room profile")
}

#[test]
fn room_delay_round_trips_and_legacy_defaults_to_zero() {
    let mut profile = legacy_room_profile(false);
    let Correction::Room(room) = &mut profile.correction else {
        panic!("room")
    };
    assert_eq!(room.channel_delay_ms, ChannelDelayMs::default());
    room.channel_delay_ms = ChannelDelayMs {
        left: 1.25,
        right: 0.0,
    };
    let loaded = Profile::from_json(&profile.to_json().unwrap()).unwrap();
    assert_eq!(loaded.correction, profile.correction);
    let Correction::Room(room) = &mut profile.correction else {
        panic!("room")
    };
    room.channel_delay_ms.right = 1.0;
    assert!(matches!(
        profile.validate(),
        Err(ProfileError::InvalidChannelDelay)
    ));
}

#[test]
fn tagged_room_bands_migrate_out_of_user_eq() {
    let profile = legacy_room_profile(true);
    let Correction::Room(room) = &profile.correction else {
        panic!("expected room correction");
    };
    assert_eq!(room.bands.len(), 1);
    assert_eq!(room.bands[0].frequency_hz, 80.0);
    assert!((room.preamp_db + 4.0).abs() < 1e-6);
    assert!(profile.eq.user_eq.parametric.bands.is_empty());
    assert!(profile.eq.user_eq.preamp_db.abs() < 1e-6);
    profile.validate().expect("migrated profile validates");
}

#[test]
fn untagged_user_eq_is_left_alone() {
    let profile = legacy_room_profile(false);
    let Correction::Room(room) = &profile.correction else {
        panic!("expected room correction");
    };
    assert!(room.bands.is_empty());
    assert_eq!(profile.eq.user_eq.parametric.bands.len(), 1);
    assert!((profile.eq.user_eq.preamp_db + 4.0).abs() < 1e-6);
}

#[test]
fn room_bands_are_capped_and_validated() {
    let mut profile = example_profile();
    profile.correction = Correction::Room(RoomRef {
        channel_delay_ms: Default::default(),
        profile_id: "rm_1".to_string(),
        path: "room/profile.json".to_string(),
        sha256: "a".repeat(64),
        bands: vec![ParametricBand {
            enabled: true,
            kind: FilterKind::Peaking,
            frequency_hz: 100.0,
            gain_db: 6.5,
            q: 1.0,
            channel: Channel::Both,
        }],
        preamp_db: 0.0,
        target: None,
        saved_targets: Vec::new(),
    });
    assert!(matches!(
        profile.validate(),
        Err(ProfileError::CorrectionBandGainOutOfRange { .. })
    ));
    if let Correction::Room(room) = &mut profile.correction {
        room.bands[0].gain_db = 3.0;
        room.preamp_db = 1.0;
    }
    assert!(matches!(
        profile.validate(),
        Err(ProfileError::CorrectionPreampOutOfRange(1.0))
    ));
}

fn room_profile(target: Option<RoomTarget>, saved_targets: Vec<SavedRoomTarget>) -> Profile {
    let mut profile = example_profile();
    profile.correction = Correction::Room(RoomRef {
        channel_delay_ms: Default::default(),
        profile_id: "rm_1".to_string(),
        path: "room/profile.json".to_string(),
        sha256: "a".repeat(64),
        bands: Vec::new(),
        preamp_db: 0.0,
        target,
        saved_targets,
    });
    profile
}

#[test]
fn room_ref_without_target_loads_and_omits_new_keys() {
    let profile = room_profile(None, Vec::new());
    let json = profile.to_json().expect("serialize");
    assert!(!json.contains("savedTargets"), "{json}");
    let value: Value = serde_json::from_str(&json).expect("json value");
    assert!(value["correction"].get("target").is_none());
    let loaded = Profile::from_json(&json).expect("load");
    assert_eq!(loaded, profile);
}

#[test]
fn room_ref_target_and_saved_targets_round_trip() {
    let profile = room_profile(
        Some(RoomTarget::default()),
        vec![
            SavedRoomTarget {
                name: "Movies".to_string(),
                target: RoomTarget::default(),
            },
            SavedRoomTarget {
                name: "Late night".to_string(),
                target: RoomTarget {
                    night_amount: 1.0,
                    ..RoomTarget::default()
                },
            },
        ],
    );
    let json = profile.to_json().expect("serialize");
    assert!(json.contains("savedTargets"), "{json}");
    let loaded = Profile::from_json(&json).expect("load");
    assert_eq!(loaded, profile);
}

fn custom_target() -> RoomTarget {
    RoomTarget {
        custom: Some(
            nf_target::curve_file::parse_curve_text("20 4\n1000 0\n20000 -6\n").expect("curve"),
        ),
        ..RoomTarget::default()
    }
}

#[test]
fn custom_room_targets_round_trip() {
    let profile = room_profile(
        Some(custom_target()),
        vec![SavedRoomTarget {
            name: "My curve".to_string(),
            target: custom_target(),
        }],
    );
    profile.validate().expect("valid");
    let json = profile.to_json().expect("serialize");
    let value: Value = serde_json::from_str(&json).expect("json value");
    assert!(value["correction"]["target"]["custom"]["points"].is_array());
    assert!(value["correction"]["savedTargets"][0]["target"]["custom"].is_object());
    let loaded = Profile::from_json(&json).expect("load");
    assert_eq!(loaded, profile);

    let plain = room_profile(Some(RoomTarget::default()), Vec::new());
    let json = plain.to_json().expect("serialize");
    assert!(!json.contains("custom"), "{json}");
}

#[test]
fn room_targets_saved_before_custom_curves_still_load() {
    let json = room_profile(None, Vec::new()).to_json().expect("serialize");
    let mut value: Value = serde_json::from_str(&json).expect("json value");
    let old_target = serde_json::json!({
        "preset": "relaxed",
        "adaptiveSlopeDbPerOct": -0.7,
        "fineTune": { "bassDb": 0.0, "trebleDb": 0.0 },
        "nightAmount": 0.0,
        "dialogue": false
    });
    value["correction"]["target"] = old_target.clone();
    value["correction"]["savedTargets"] =
        serde_json::json!([{ "name": "Old", "target": old_target }]);
    let loaded = Profile::from_json(&value.to_string()).expect("load");
    let Correction::Room(room) = loaded.correction else {
        panic!("room correction");
    };
    assert_eq!(room.target.expect("target").custom, None);
    assert_eq!(room.saved_targets[0].target.custom, None);
}

#[test]
fn invalid_custom_room_targets_are_rejected() {
    let mut target = custom_target();
    if let Some(custom) = &mut target.custom {
        custom.points[1].hz = 10.0;
    }
    assert!(matches!(
        room_profile(Some(target.clone()), Vec::new()).validate(),
        Err(ProfileError::Target(_))
    ));
    let saved = vec![SavedRoomTarget {
        name: "Bad".to_string(),
        target,
    }];
    assert!(matches!(
        room_profile(None, saved).validate(),
        Err(ProfileError::Target(_))
    ));
}

#[test]
fn saved_room_targets_are_validated() {
    let many: Vec<SavedRoomTarget> = (0..17)
        .map(|index| SavedRoomTarget {
            name: format!("T{index}"),
            target: RoomTarget::default(),
        })
        .collect();
    assert!(matches!(
        room_profile(None, many).validate(),
        Err(ProfileError::TooManySavedRoomTargets(17))
    ));

    let blank = vec![SavedRoomTarget {
        name: "   ".to_string(),
        target: RoomTarget::default(),
    }];
    assert!(matches!(
        room_profile(None, blank).validate(),
        Err(ProfileError::InvalidSavedRoomTargetName(_))
    ));

    let long = vec![SavedRoomTarget {
        name: "x".repeat(65),
        target: RoomTarget::default(),
    }];
    assert!(matches!(
        room_profile(None, long).validate(),
        Err(ProfileError::InvalidSavedRoomTargetName(_))
    ));

    let duplicated = vec![
        SavedRoomTarget {
            name: "A".to_string(),
            target: RoomTarget::default(),
        },
        SavedRoomTarget {
            name: " A ".to_string(),
            target: RoomTarget::default(),
        },
    ];
    assert!(matches!(
        room_profile(None, duplicated).validate(),
        Err(ProfileError::DuplicateSavedRoomTargetName(name)) if name == "A"
    ));

    let out_of_range = RoomTarget {
        fine_tune: nf_target::room::FineTune {
            bass_db: 9.0,
            treble_db: 0.0,
        },
        ..RoomTarget::default()
    };
    assert!(matches!(
        room_profile(Some(out_of_range), Vec::new()).validate(),
        Err(ProfileError::Target(_))
    ));
}
