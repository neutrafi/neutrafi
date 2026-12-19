use super::*;
use crate::test_support::*;
use nf_eq::FilterKind;
use nf_test_support::env_cases;
use proptest::prelude::*;
use serde_json::Value;

fn synthetic_profile() -> RoomProfile {
    RoomProfile {
        schema_version: ROOM_PROFILE_SCHEMA_VERSION,
        kind: ROOM_PROFILE_KIND.to_string(),
        id: "7C9E".to_string(),
        created_at: Some("2026-01-01T00:00:00Z".to_string()),
        device: RoomDevice {
            platform: "macos".to_string(),
            uid: "device-uid".to_string(),
            sample_rate: 48_000,
            channel_map: vec!["L".to_string(), "R".to_string()],
        },
        seat_id: "main".to_string(),
        mic: RoomMicRef {
            model: "UMIK-1".to_string(),
            serial: Some("0000001".to_string()),
            orientation: Some("90".to_string()),
            calibration: Some(RoomSidecar {
                path: "mic/cal.txt".to_string(),
                sha256: "a".repeat(64),
            }),
        },
        measurements: vec![RoomMeasurement {
            id: "p0-L".to_string(),
            channel: RoomChannel::Left,
            ir: RoomSidecar {
                path: "ir/p0-L.wav".to_string(),
                sha256: "b".repeat(64),
            },
            direct_delay_samples: 37,
            snr_db: Some(42.0),
            calibration_applied: true,
        }],
        positions: vec![RoomPositionIndex {
            id: "p0".to_string(),
            label: "Point 1".to_string(),
            channels: vec!["L".to_string()],
            measurements: vec!["p0-L".to_string()],
        }],
        target: RoomTarget {
            curve: vec![
                RoomTargetPoint { hz: 20.0, db: 6.0 },
                RoomTargetPoint {
                    hz: 1_000.0,
                    db: 0.0,
                },
                RoomTargetPoint {
                    hz: 20_000.0,
                    db: -6.0,
                },
            ],
            max_boost_db: 6.0,
            max_cut_db: 12.0,
            smoothing_octaves: 1.0 / 6.0,
        },
        filter: RoomFilter {
            kind: RoomFilterKind::Iir,
            sample_rate: 48_000,
            bands: vec![RoomFilterBand {
                kind: FilterKind::Peaking,
                hz: 63.0,
                gain_db: -4.2,
                q: 4.0,
                channel: nf_eq::Channel::Both,
            }],
            preamp_db: -3.1,
        },
        verification: Some(RoomVerification {
            deviation_rms_db: Some(1.8),
            measured_at: None,
        }),
    }
}

#[test]
fn checked_in_profile_fixture_parses() {
    let profile = RoomProfile::from_json(include_str!(
        "../../../../fixtures/room/profile/example-room-profile.json"
    ))
    .unwrap();
    assert_eq!(profile.id, "7C9E0000000000000000000000000001");
    assert_eq!(profile.measurements.len(), 2);
    assert_eq!(profile.filter.bands[0].gain_db, -4.2);
    assert_eq!(profile.target.max_boost_db, 6.0);
}

#[test]
fn json_round_trip_matches_the_profile_shape() {
    let profile = synthetic_profile();
    let json = profile.to_json_pretty().unwrap();
    assert!(json.contains("\"schemaVersion\": 1"));
    assert!(json.contains("\"kind\": \"neutrafi.roomProfile\""));
    assert!(json.contains("\"directDelaySamples\": 37"));
    assert!(json.contains("\"maxBoostDb\": 6.0"));
    let parsed = RoomProfile::from_json(&json).unwrap();
    assert_eq!(parsed, profile);
}

#[test]
fn newer_versions_are_rejected_before_reinterpretation() {
    let mut value: Value = serde_json::from_str(&synthetic_profile().to_json().unwrap()).unwrap();
    value["schemaVersion"] = Value::from(2);
    assert!(matches!(
        RoomProfile::from_json(&value.to_string()),
        Err(RoomProfileError::UnsupportedVersion(2))
    ));
    value.as_object_mut().unwrap().remove("schemaVersion");
    assert!(matches!(
        RoomProfile::from_json(&value.to_string()),
        Err(RoomProfileError::MissingVersion)
    ));
}

#[test]
fn validation_rejects_caps_paths_hashes_and_curve_order() {
    let mut profile = synthetic_profile();
    profile.filter.bands[0].gain_db = 7.0;
    assert!(profile.validate().is_err());

    let mut profile = synthetic_profile();
    profile.filter.bands[0].gain_db = -13.0;
    assert!(profile.validate().is_err());

    let mut profile = synthetic_profile();
    profile.measurements[0].ir.path = "../outside.wav".to_string();
    assert!(profile.validate().is_err());

    let mut profile = synthetic_profile();
    profile.measurements[0].ir.path = "/absolute.wav".to_string();
    assert!(profile.validate().is_err());

    let mut profile = synthetic_profile();
    profile.mic.calibration.as_mut().unwrap().sha256 = "not-a-hash".to_string();
    assert!(profile.validate().is_err());

    let mut profile = synthetic_profile();
    profile.target.curve.swap(0, 1);
    assert!(profile.validate().is_err());

    let mut profile = synthetic_profile();
    profile.target.max_boost_db = 9.0;
    assert!(profile.validate().is_err());

    let mut profile = synthetic_profile();
    profile.kind = "other".to_string();
    assert!(profile.validate().is_err());
}

#[test]
fn too_many_bands_are_rejected() {
    let mut profile = synthetic_profile();
    profile.filter.bands = (0..17)
        .map(|_| RoomFilterBand {
            kind: FilterKind::Peaking,
            hz: 1_000.0,
            gain_db: -1.0,
            q: 1.0,
            channel: nf_eq::Channel::Both,
        })
        .collect();
    assert!(profile.validate().is_err());
}

#[test]
fn non_finite_and_out_of_range_values_are_rejected() {
    let mut profile = synthetic_profile();
    profile.device.sample_rate = 0;
    assert!(profile.validate().is_err());

    let mut profile = synthetic_profile();
    profile.target.curve[0].db = f64::NAN;
    assert!(profile.validate().is_err());

    let mut profile = synthetic_profile();
    profile.filter.preamp_db = f32::INFINITY;
    assert!(profile.validate().is_err());
}

const ROOM: &str = include_str!("../../../../fixtures/room/profile/example-room-profile.json");

proptest! {
    #![proptest_config(ProptestConfig { cases: env_cases(64), ..ProptestConfig::default() })]

    #[test]
    fn from_json_never_panics_on_arbitrary_bytes(bytes in prop::collection::vec(any::<u8>(), 0..500)) {
        let text = String::from_utf8_lossy(&bytes);
        let _ = RoomProfile::from_json(&text);
    }

    #[test]
    fn from_json_never_panics_on_random_json(value in json_value(3)) {
        let _ = RoomProfile::from_json(&value.to_string());
    }

    #[test]
    fn from_json_never_panics_on_mutated_fixture(text in mutated_text(ROOM)) {
        let _ = RoomProfile::from_json(&text);
    }

    #[test]
    fn from_json_never_panics_on_mutated_fixture_fields(seed in prop::collection::vec(any::<u8>(), 0..64)) {
        let mut value: Value = serde_json::from_str(ROOM).expect("room profile fixture");
        mutate_json_value(&mut value, &seed);
        let _ = RoomProfile::from_json(&value.to_string());
    }
}
