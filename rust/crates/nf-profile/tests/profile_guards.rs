//! Whole-profile guards through the public `Profile::validate`: the schema
//! version, provenance count and each provenance field, the output binding,
//! and the room-correction fields that the room module checks.

use nf_eq::{Channel, FilterKind, ParametricBand};
use nf_profile::{
    ChannelDelayMs, Correction, Profile, ProfileError, ProvenanceEntry, RoomRef,
    MAX_CORRECTION_BANDS, MAX_PROVENANCE_ENTRIES, SCHEMA_VERSION,
};

const EXAMPLE: &str = include_str!("../../../fixtures/profiles/example-profile.json");

fn example() -> Profile {
    let profile = Profile::from_json(EXAMPLE).expect("example profile");
    profile.validate().expect("example is valid");
    profile
}

fn room(path: &str, profile_id: &str) -> RoomRef {
    RoomRef {
        channel_delay_ms: ChannelDelayMs::default(),
        profile_id: profile_id.to_string(),
        path: path.to_string(),
        sha256: "a".repeat(64),
        bands: Vec::new(),
        preamp_db: 0.0,
        target: None,
        saved_targets: Vec::new(),
    }
}

fn band(gain_db: f32) -> ParametricBand {
    ParametricBand {
        enabled: true,
        kind: FilterKind::Peaking,
        frequency_hz: 1_000.0,
        gain_db,
        q: 1.0,
        channel: Channel::Both,
    }
}

#[test]
fn schema_version_must_be_the_one_this_build_writes() {
    let mut profile = example();
    profile.schema_version = SCHEMA_VERSION + 1;
    assert!(matches!(
        profile.validate(),
        Err(ProfileError::UnsupportedSchemaVersion { found, supported })
            if found == SCHEMA_VERSION + 1 && supported == SCHEMA_VERSION
    ));
}

#[test]
fn provenance_is_capped_and_each_entry_must_be_complete() {
    let mut crowded = example();
    let entry = crowded.provenance[0].clone();
    crowded.provenance = vec![entry.clone(); MAX_PROVENANCE_ENTRIES + 1];
    assert!(matches!(
        crowded.validate(),
        Err(ProfileError::TooManyProvenanceEntries(n)) if n == MAX_PROVENANCE_ENTRIES + 1
    ));

    type Blank = fn(&mut ProvenanceEntry);
    let table: [(&str, Blank); 3] = [
        ("source", |e| e.source = " ".into()),
        ("licence", |e| e.licence = String::new()),
        ("timestamp", |e| e.retrieved_at = String::new()),
    ];
    for (name, blank) in table {
        let mut profile = example();
        let mut second = profile.provenance[0].clone();
        blank(&mut second);
        profile.provenance.push(second);
        let error = profile.validate().expect_err(name);
        let expected = match name {
            "source" => ProfileError::EmptyProvenanceSource(1),
            "licence" => ProfileError::EmptyProvenanceLicence(1),
            _ => ProfileError::EmptyProvenanceTimestamp(1),
        };
        assert_eq!(error.to_string(), expected.to_string(), "{name}");
    }
}

#[test]
fn output_binding_names_a_platform_device_and_channels() {
    let mut no_platform = example();
    no_platform.output.platform = String::new();
    assert_eq!(
        no_platform.validate().unwrap_err().to_string(),
        ProfileError::EmptyPlatform.to_string()
    );

    let mut unknown_platform = example();
    unknown_platform.output.platform = "ios".into();
    assert_eq!(
        unknown_platform.validate().unwrap_err().to_string(),
        ProfileError::UnknownPlatform("ios".into()).to_string()
    );

    let mut no_device = example();
    no_device.output.device_uid = " ".into();
    assert_eq!(
        no_device.validate().unwrap_err().to_string(),
        ProfileError::EmptyDeviceUid.to_string()
    );

    let mut blank_label = example();
    blank_label.output.channel_map = vec!["L".into(), " ".into()];
    assert_eq!(
        blank_label.validate().unwrap_err().to_string(),
        ProfileError::EmptyChannelLabel.to_string()
    );

    let mut no_channels = example();
    no_channels.output.channel_map.clear();
    assert!(matches!(
        no_channels.validate(),
        Err(ProfileError::InvalidChannelCount(0))
    ));
}

#[test]
fn room_correction_fields_are_checked_inside_the_profile() {
    let mut blank_id = example();
    blank_id.correction = Correction::Room(room("room/profile.json", " "));
    assert!(matches!(
        blank_id.validate(),
        Err(ProfileError::EmptyRoomProfileId)
    ));

    let mut blank_path = example();
    blank_path.correction = Correction::Room(room("  ", "rm_1"));
    assert!(matches!(
        blank_path.validate(),
        Err(ProfileError::AbsoluteRoomPath(path)) if path.trim().is_empty()
    ));

    let mut bad_delay = example();
    let mut delayed = room("room/profile.json", "rm_1");
    delayed.channel_delay_ms = ChannelDelayMs {
        left: 1.0,
        right: 2.0,
    };
    bad_delay.correction = Correction::Room(delayed);
    assert!(matches!(
        bad_delay.validate(),
        Err(ProfileError::InvalidChannelDelay)
    ));

    let mut crowded = example();
    let mut many = room("room/profile.json", "rm_1");
    many.bands = vec![band(1.0); MAX_CORRECTION_BANDS + 1];
    crowded.correction = Correction::Room(many);
    assert!(matches!(
        crowded.validate(),
        Err(ProfileError::TooManyCorrectionBands(n)) if n == MAX_CORRECTION_BANDS + 1
    ));

    let mut loud = example();
    let mut boosted = room("room/profile.json", "rm_1");
    boosted.bands = vec![band(1.0), band(9.0)];
    loud.correction = Correction::Room(boosted);
    assert!(matches!(
        loud.validate(),
        Err(ProfileError::CorrectionBandGainOutOfRange { index: 1, .. })
    ));

    let mut unplaced = example();
    let mut zero_hz = room("room/profile.json", "rm_1");
    zero_hz.bands = vec![ParametricBand {
        frequency_hz: 0.0,
        ..band(1.0)
    }];
    unplaced.correction = Correction::Room(zero_hz);
    assert!(matches!(
        unplaced.validate(),
        Err(ProfileError::InvalidCorrectionBand { index: 0, .. })
    ));

    let mut fine = example();
    fine.correction = Correction::Room(room("room/profile.json", "rm_1"));
    assert!(fine.validate().is_ok());
}
