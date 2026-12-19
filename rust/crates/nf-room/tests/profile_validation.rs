//! Room-profile validation through the public schema: every rejected field
//! of the checked-in example, its message, the JSON and file entry points,
//! and the save/load round trip. Files go under a fresh temporary directory.

use nf_room::schema::{
    RoomChannel, RoomFilterBand, RoomPositionIndex, RoomProfile, RoomProfileError, RoomTargetPoint,
    ROOM_PROFILE_SCHEMA_VERSION,
};
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};

const EXAMPLE: &str = include_str!("../../../fixtures/room/profile/example-room-profile.json");
static NEXT: AtomicUsize = AtomicUsize::new(0);

fn example() -> RoomProfile {
    RoomProfile::from_json(EXAMPLE).expect("checked-in example parses")
}

fn position(id: &str, measurements: Vec<&str>) -> RoomPositionIndex {
    RoomPositionIndex {
        id: id.to_string(),
        label: "Point".to_string(),
        channels: vec!["L".to_string()],
        measurements: measurements.into_iter().map(str::to_string).collect(),
    }
}

fn fresh_dir() -> PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "nf-room-profile-{}-{}",
        std::process::id(),
        NEXT.fetch_add(1, Ordering::SeqCst)
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("create temp dir");
    dir
}

#[test]
fn the_example_is_valid_and_round_trips_through_json_and_disk() {
    let profile = example();
    assert!(profile.validate().is_ok());
    assert_eq!(profile.schema_version, ROOM_PROFILE_SCHEMA_VERSION);
    assert_eq!(profile.measurements[0].channel, RoomChannel::Left);
    let text = profile.to_json_pretty().expect("pretty json");
    assert_eq!(RoomProfile::from_json(&text).unwrap(), profile);

    let dir = fresh_dir();
    let path = dir.join("profile.json");
    profile.save(&path).expect("save");
    assert_eq!(RoomProfile::load(&path).unwrap(), profile);
    assert!(matches!(
        RoomProfile::load(dir.join("absent.json")),
        Err(RoomProfileError::Io(_))
    ));
}

#[test]
fn invalid_profiles_are_not_written_to_disk() {
    let dir = fresh_dir();
    let path = dir.join("bad.json");
    let mut profile = example();
    profile.id = "   ".to_string();
    assert!(matches!(
        profile.save(&path),
        Err(RoomProfileError::EmptyField("id"))
    ));
    assert!(!path.exists());
    assert!(profile.to_json().is_err());
}

#[test]
fn top_level_fields_are_checked_in_order() {
    type Mutation = fn(&mut RoomProfile);
    let table: Vec<(&str, Mutation, &str)> = vec![
        (
            "future schema",
            |p| p.schema_version = 2,
            "unsupported room-profile schemaVersion 2 (this build supports 1)",
        ),
        (
            "other kind",
            |p| p.kind = "other".into(),
            "unexpected document kind \"other\" (expected neutrafi.roomProfile)",
        ),
        ("blank id", |p| p.id = " \t".into(), "id must not be empty"),
        (
            "blank seat",
            |p| p.seat_id = String::new(),
            "seatId must not be empty",
        ),
        (
            "blank created at",
            |p| p.created_at = Some(" ".into()),
            "createdAt must not be empty",
        ),
        (
            "blank platform",
            |p| p.device.platform = String::new(),
            "device.platform must not be empty",
        ),
        (
            "blank device uid",
            |p| p.device.uid = String::new(),
            "device.uid must not be empty",
        ),
        (
            "no channels",
            |p| p.device.channel_map.clear(),
            "device.channelMap must not be empty",
        ),
        (
            "blank mic model",
            |p| p.mic.model = String::new(),
            "mic.model must not be empty",
        ),
        (
            "blank position id",
            |p| p.positions.push(position("", vec![])),
            "position.id must not be empty",
        ),
        (
            "dangling position",
            |p| p.positions.push(position("p0", vec!["missing"])),
            "position.measurements must not be empty",
        ),
        (
            "empty target",
            |p| p.target.curve.clear(),
            "target.curve must not be empty",
        ),
        (
            "cut above the cap",
            |p| p.target.max_cut_db = 13.0,
            "invalid target.maxCutDb value 13",
        ),
        (
            "NaN smoothing",
            |p| p.target.smoothing_octaves = f32::NAN,
            "invalid target.smoothingOctaves: value is not finite or out of range",
        ),
        (
            "zero band frequency",
            |p| p.filter.bands[0].hz = 0.0,
            "band 0: frequency must be finite and between 1 and 24000 Hz",
        ),
        (
            "Q below range",
            |p| p.filter.bands[0].q = 0.05,
            "band 0: Q must be between 0.1 and 18",
        ),
        (
            "bad filter rate",
            |p| p.filter.sample_rate = 7_999,
            "invalid sample rate 7999 Hz",
        ),
        (
            "NaN verification",
            |p| p.verification.as_mut().unwrap().deviation_rms_db = Some(f32::NAN),
            "invalid verification.deviationRmsDb: value is not finite or out of range",
        ),
        (
            "blank measurement id",
            |p| p.measurements[0].id = String::new(),
            "measurement.id must not be empty",
        ),
        (
            "NaN snr",
            |p| p.measurements[0].snr_db = Some(f32::NAN),
            "invalid measurement.snrDb: value is not finite or out of range",
        ),
    ];
    for (name, mutate, message) in table {
        let mut profile = example();
        mutate(&mut profile);
        let error = profile.validate().expect_err(name);
        assert_eq!(error.to_string(), message, "{name}");
    }
}

#[test]
fn file_paths_and_hashes_must_stay_inside_the_profile() {
    let mut escaping = example();
    escaping.measurements[0].ir.path = "../outside.wav".to_string();
    assert!(matches!(
        escaping.validate(),
        Err(RoomProfileError::EscapingPath { .. })
    ));

    let mut absolute = example();
    absolute.mic.calibration.as_mut().unwrap().path = "/etc/cal.txt".to_string();
    assert!(matches!(
        absolute.validate(),
        Err(RoomProfileError::EscapingPath { .. })
    ));

    let mut short_hash = example();
    short_hash.measurements[0].ir.sha256 = "abc".to_string();
    assert!(matches!(
        short_hash.validate(),
        Err(RoomProfileError::InvalidSha256(_))
    ));
}

#[test]
fn filter_bands_and_target_points_are_checked_one_by_one() {
    let mut profile = example();
    let band: RoomFilterBand = profile.filter.bands[0];
    profile.filter.bands.push(band);
    assert!(profile.validate().is_ok(), "two bands are fine");

    let mut many = example();
    let band = many.filter.bands[0];
    many.filter.bands = vec![band; 17];
    assert!(many.validate().is_err(), "17 bands exceed the limit");

    let mut unordered = example();
    unordered.target.curve = vec![
        RoomTargetPoint {
            hz: 1_000.0,
            db: 0.0,
        },
        RoomTargetPoint { hz: 20.0, db: 3.0 },
    ];
    assert!(
        unordered.validate().is_err(),
        "curve must rise in frequency"
    );
}
