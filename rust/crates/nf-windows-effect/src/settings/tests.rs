//! Settings reader: size, JSON, version, value ranges and links.

use super::*;
use crate::fixtures::{params, TempDir};

fn json(params: &LiveParams) -> String {
    serde_json::to_string(params).expect("json")
}

#[test]
fn a_valid_file_round_trips() {
    let original = params(true, -6.0);
    let parsed = parse(json(&original).as_bytes()).expect("valid");
    assert_eq!(parsed, original);
}

#[test]
fn bad_json_is_refused() {
    assert_eq!(parse(b"{ nope"), Err(SettingsError::BadJson));
    assert_eq!(parse(b"[1, 2]"), Err(SettingsError::BadJson));
    assert_eq!(parse(b""), Err(SettingsError::BadJson));
}

#[test]
fn a_nan_is_refused_because_json_cannot_carry_one() {
    let text = json(&params(true, -6.0)).replace("-6.0", "NaN");
    assert_eq!(parse(text.as_bytes()), Err(SettingsError::BadJson));
}

#[test]
fn an_infinite_value_is_refused() {
    let text = json(&params(true, -6.0)).replace("-6.0", "1e39");
    assert!(parse(text.as_bytes()).is_err());
}

#[test]
fn a_wrong_version_is_named_as_such() {
    let mut other = params(true, -6.0);
    other.version = nf_live::LIVE_PARAMS_VERSION - 1;
    assert_eq!(
        parse(json(&other).as_bytes()),
        Err(SettingsError::WrongVersion)
    );
    // A newer file with fields this version does not know is still a version error.
    let newer = r#"{"version": 9, "something": 1}"#;
    assert_eq!(parse(newer.as_bytes()), Err(SettingsError::WrongVersion));
}

#[test]
fn out_of_range_values_are_refused_by_key() {
    let mut loud = params(true, 30.0);
    assert_eq!(validate(&loud), Err(SettingsError::Invalid("eq")));

    loud = params(true, -6.0);
    loud.compare_offset_db = 40.0;
    assert_eq!(
        validate(&loud),
        Err(SettingsError::Invalid("compareOffsetDb"))
    );

    loud = params(true, -6.0);
    loud.limiter_ceiling_dbfs = 3.0;
    assert_eq!(
        validate(&loud),
        Err(SettingsError::Invalid("limiterCeilingDbfs"))
    );

    loud = params(true, -6.0);
    loud.channel_delay_ms = [5.0, 5.0];
    assert_eq!(
        validate(&loud),
        Err(SettingsError::Invalid("channelDelayMs"))
    );

    loud = params(true, -6.0);
    loud.channel_delay_ms = [f32::NAN, 0.0];
    assert_eq!(
        validate(&loud),
        Err(SettingsError::Invalid("channelDelayMs"))
    );
}

#[test]
fn a_route_out_of_range_is_refused() {
    type Change = fn(&mut nf_live::Route);
    let refused = |change: Change| {
        let mut params = params(true, -6.0);
        change(&mut params.route);
        validate(&params)
    };
    assert_eq!(refused(|route| route.channels = [6, 7]), Ok(()));
    let cases: [(Change, &str); 4] = [
        (|route| route.channels = [1, 1], "route.channels"),
        (|route| route.trim_db = 12.1, "route.trimDb"),
        (|route| route.trim_db = f32::NAN, "route.trimDb"),
        (|route| route.balance = -51, "route.balance"),
    ];
    for (change, key) in cases {
        assert_eq!(refused(change), Err(SettingsError::Invalid(key)));
    }
}

#[test]
fn a_check_offset_or_matrix_out_of_range_is_refused() {
    let mut loud = params(true, -6.0);
    loud.check = Some(nf_live::CheckParams {
        curve: None,
        matrix: [1.0, 0.0, 0.0, 1.0],
        offset_db: 20.0,
    });
    assert_eq!(
        validate(&loud),
        Err(SettingsError::Invalid("check.offsetDb"))
    );

    loud.check = Some(nf_live::CheckParams {
        curve: None,
        matrix: [2.0, 0.0, 0.0, 1.0],
        offset_db: 0.0,
    });
    assert_eq!(validate(&loud), Err(SettingsError::Invalid("check.matrix")));
}

#[test]
fn a_band_out_of_range_in_the_correction_is_refused() {
    let mut loud = params(true, -6.0);
    loud.correction = nf_correction::CorrectionSettings {
        enabled: true,
        source: nf_correction::CorrectionSource::Room,
        bands: vec![nf_eq::ParametricBand {
            gain_db: 9.0,
            ..nf_eq::ParametricBand::default()
        }],
        preamp_db: -3.0,
    };
    assert_eq!(validate(&loud), Err(SettingsError::Invalid("correction")));
}

#[test]
fn a_target_with_a_wrong_band_or_too_many_is_refused() {
    let mut loud = params(true, -6.0);
    loud.target = vec![nf_eq::ParametricBand::default(); nf_eq::MAX_PARAMETRIC_BANDS];
    assert_eq!(validate(&loud), Ok(()));
    loud.target.push(nf_eq::ParametricBand::default());
    assert_eq!(validate(&loud), Err(SettingsError::Invalid("target")));

    loud.target = vec![nf_eq::ParametricBand {
        gain_db: 90.0,
        ..nf_eq::ParametricBand::default()
    }];
    assert_eq!(validate(&loud), Err(SettingsError::Invalid("target")));
}

#[test]
fn a_file_that_builds_at_the_rate_is_accepted() {
    assert_eq!(validate_for_rate(&params(true, -6.0), 48_000), Ok(()));
}

#[test]
fn a_missing_file_is_missing() {
    let dir = TempDir::new("missing");
    let file = FileSettings::new(dir.path().join("absent.json"));
    assert_eq!(file.read(), Err(SettingsError::Missing));
    assert_eq!(file.stamp(), None);
}

#[test]
fn a_file_over_64_kib_is_refused_before_it_is_read() {
    let dir = TempDir::new("large");
    let path = dir.path().join("big.json");
    std::fs::write(&path, vec![b' '; (MAX_SETTINGS_BYTES + 1) as usize]).expect("write");
    assert_eq!(FileSettings::new(path).read(), Err(SettingsError::TooLarge));
}

#[test]
fn a_file_at_the_limit_is_read() {
    let dir = TempDir::new("limit");
    let path = dir.path().join("edge.json");
    let mut text = json(&params(true, -6.0));
    text.push_str(&" ".repeat(MAX_SETTINGS_BYTES as usize - text.len()));
    std::fs::write(&path, text).expect("write");
    assert!(FileSettings::new(path).read().is_ok());
}

#[test]
fn a_directory_in_place_of_the_file_is_not_a_plain_file() {
    let dir = TempDir::new("dir");
    let path = dir.path().join("live.json");
    std::fs::create_dir(&path).expect("mkdir");
    assert_eq!(
        FileSettings::new(path).read(),
        Err(SettingsError::NotPlainFile)
    );
}

#[cfg(unix)]
#[test]
fn a_link_is_never_followed() {
    let dir = TempDir::new("link");
    let target = dir.path().join("target.json");
    std::fs::write(&target, json(&params(true, -6.0))).expect("write");
    let link = dir.path().join("live.json");
    std::os::unix::fs::symlink(&target, &link).expect("link");
    assert_eq!(
        FileSettings::new(link).read(),
        Err(SettingsError::NotPlainFile)
    );
}

#[test]
fn the_stamp_changes_when_the_file_changes() {
    let dir = TempDir::new("stamp");
    let path = dir.path().join("live.json");
    std::fs::write(&path, "{}").expect("write");
    let file = FileSettings::new(path.clone());
    let before = file.stamp();
    std::fs::write(&path, "{ }  ").expect("write");
    assert_ne!(file.stamp(), before);
}

#[test]
fn the_error_text_never_carries_file_content() {
    let text = SettingsError::Invalid("eq").describe();
    assert_eq!(text, "settings value eq is invalid");
    assert!(!text.contains("{"));
}
