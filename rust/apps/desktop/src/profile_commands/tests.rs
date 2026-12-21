use super::*;
use nf_target::{TargetParams, TargetShape};

const VALID_PARAMETRIC: &str = "Preamp: -6.0 dB\nFilter 1: ON PK Fc 100 Hz Gain 3.0 dB Q 1.0\n";

#[test]
fn target_sample_returns_one_finite_value_per_point() {
    let points = vec![20.0, 105.0, 1_000.0, 10_000.0, 20_000.0];
    let values =
        target_sample(TargetParams::default(), points.clone(), None).expect("default target");
    assert_eq!(values.len(), points.len());
    assert!(values.iter().all(|value| value.is_finite()));
    assert!(target_sample(TargetParams::default(), Vec::new(), None)
        .expect("no points")
        .is_empty());
}

#[test]
fn missing_shape_means_the_default_shape() {
    let points = vec![100.0, 3_000.0, 8_000.0];
    let implicit = target_sample(TargetParams::default(), points.clone(), None).unwrap();
    let explicit = target_sample(
        TargetParams::default(),
        points,
        Some(TargetShape::default()),
    )
    .unwrap();
    assert_eq!(implicit, explicit);
}

#[test]
fn out_of_range_sliders_are_rejected_with_target_invalid() {
    let bad_params = [
        TargetParams {
            bass_db: 1_000.0,
            ..TargetParams::default()
        },
        TargetParams {
            tilt_db_at_20k: f64::NAN,
            ..TargetParams::default()
        },
        TargetParams {
            treble_db: -1_000.0,
            ..TargetParams::default()
        },
    ];
    for params in bad_params {
        let error = target_sample(params, vec![1_000.0], None).expect_err("bad slider");
        assert_eq!(error.code, "target.invalid");
    }
}

#[test]
fn out_of_range_ear_gain_is_rejected_with_target_invalid() {
    let shape = TargetShape {
        ear_gain_db: f64::INFINITY,
    };
    let error =
        target_sample(TargetParams::default(), vec![3_000.0], Some(shape)).expect_err("bad shape");
    assert_eq!(error.code, "target.invalid");
}

#[test]
fn headphone_text_import_reports_the_bad_line() {
    let imported = headphone_import_text(VALID_PARAMETRIC.to_string(), "Test Cans".to_string())
        .expect("valid parametric text");
    assert_eq!(imported.model_name, "Test Cans");
    assert_eq!(imported.bands.len(), 1);
    assert!(imported.points.is_empty());
    assert_eq!(
        imported.file_sha256,
        nf_headphone::sha256_hex(VALID_PARAMETRIC.as_bytes())
    );

    let boosted = "Preamp: -6.0 dB\nFilter 1: ON PK Fc 100 Hz Gain 21.0 dB Q 1.0\n";
    let error = headphone_import_text(boosted.to_string(), "Test Cans".to_string())
        .expect_err("boost over the cap");
    assert!(
        error
            .message
            .contains("headphone correction range -20..+20 dB"),
        "{}",
        error.message
    );
    assert_eq!(error.line, Some(2));
}

#[test]
fn headphone_text_import_refuses_empty_names_and_unknown_formats() {
    let empty_name = headphone_import_text(VALID_PARAMETRIC.to_string(), "  ".to_string());
    assert!(empty_name.is_err());
    let unknown = headphone_import_text("Hello world".to_string(), "Test Cans".to_string());
    assert!(unknown.is_err());
}

#[test]
fn a_profile_list_change_is_announced_only_when_it_succeeded() {
    let announced = std::cell::Cell::new(false);
    let saved: Result<u8, &str> = announce_list_change(Ok(1), || announced.set(true));
    assert_eq!(saved, Ok(1));
    assert!(announced.get());

    let announced = std::cell::Cell::new(false);
    let refused: Result<u8, &str> = announce_list_change(Err("refused"), || announced.set(true));
    assert_eq!(refused, Err("refused"));
    assert!(!announced.get());
}
