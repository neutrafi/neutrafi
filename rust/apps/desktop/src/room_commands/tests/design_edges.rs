use super::*;
use crate::room_commands::design::DesignOptions;

#[test]
fn design_errors_keep_the_caps_code_for_invalid_caps_only() {
    let caps = design_error(nf_room::DesignError::InvalidCaps);
    assert_eq!(caps.code, "room.design.caps");
    assert_eq!(caps.message, "invalid design caps");

    let cases = [
        (
            nf_room::DesignError::TooFewPoints(3),
            "need at least 8 usable design points (got 3)",
        ),
        (
            nf_room::DesignError::InvalidSampleRate(4_000),
            "sample rate must be between 8000 and 384000 Hz (got 4000)",
        ),
        (nf_room::DesignError::InvalidBand, "band is invalid"),
    ];
    for (error, message) in cases {
        let mapped = design_error(error);
        assert_eq!(mapped.code, "room.design");
        assert_eq!(mapped.message, message);
    }
}

#[test]
fn design_names_an_analysis_that_is_not_cached() {
    let options = DesignOptions {
        target: TargetParams::default(),
        caps: None,
        correct_level: false,
        align_arrival: None,
        room_target: None,
        fit_magnitude: false,
        channel_selection: None,
    };
    let error =
        design_blocking_with(Some("analysis-never-cached".to_string()), None, options).unwrap_err();
    assert_eq!(error.code, "room.design.no_analysis");
    assert!(
        error
            .message
            .contains("`analysis-never-cached` is not cached"),
        "{}",
        error.message
    );
}
