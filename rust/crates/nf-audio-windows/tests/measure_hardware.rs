//! WASAPI checks that need a real render and capture endpoint, so they run on
//! Windows only. A machine without such an endpoint (CI runners have none) skips
//! each check with a printed reason. With `NF_WASAPI_TESTS=require` the same
//! check fails instead.
//!
//! The measurement checks play a sweep through the default speakers.

#![cfg(windows)]

use nf_audio_windows::measurement::{
    default_output_uid, list_input_devices, output_channel_count, PLATFORM,
};
use nf_measure::{install_platform, MeasureConfig, MeasureError, MeasurementSession};
use std::time::Duration;

/// Prints the reason and returns, or panics when the run requires the hardware.
fn skip(test: &str, reason: &str) {
    let required = std::env::var("NF_WASAPI_TESTS").is_ok_and(|value| value == "require");
    assert!(!required, "{test}: required hardware is missing: {reason}");
    println!("skipped {test}: {reason}");
}

/// The default output and the first input, or `None` after a printed skip.
fn endpoints(test: &str) -> Option<(String, String)> {
    install_platform(&PLATFORM);
    let inputs = list_input_devices().expect("listing capture endpoints");
    let Some(input) = inputs.first() else {
        skip(test, "no active capture endpoint");
        return None;
    };
    let Ok(output) = default_output_uid() else {
        skip(test, "no default render endpoint");
        return None;
    };
    Some((output, input.uid.clone()))
}

/// Short lead-in and tail so the checks finish quickly; the sweep stays the default.
fn short_config(output_uid: String, input_uid: String) -> MeasureConfig {
    MeasureConfig {
        output_uid,
        input_uid,
        pre_roll_s: 0.25,
        tail_s: 0.25,
        ..MeasureConfig::default()
    }
}

#[test]
fn inputs_are_capture_endpoints_with_channels() {
    install_platform(&PLATFORM);
    let inputs = list_input_devices().expect("listing capture endpoints");
    if inputs.is_empty() {
        skip("inputs_are_capture_endpoints", "no active capture endpoint");
    }
    for input in &inputs {
        assert!(
            input.uid.starts_with("{0.0.1."),
            "{} is not a capture endpoint ID",
            input.uid
        );
        assert!(input.input_channels >= 1);
        assert!(input.nominal_sample_rate > 0.0);
        assert_eq!(input.output_channels, 0);
    }
}

#[test]
fn default_output_has_channels() {
    install_platform(&PLATFORM);
    let Ok(uid) = default_output_uid() else {
        skip("default_output_has_channels", "no default render endpoint");
        return;
    };
    let channels = output_channel_count(&uid).expect("mix format of the default output");
    assert!(channels >= 1);
}

#[test]
fn measurement_with_default_devices_returns_frames() {
    let Some((output_uid, input_uid)) = endpoints("measurement_with_default_devices") else {
        return;
    };
    let config = short_config(output_uid, input_uid);
    let planned = config.sample_rate as usize;
    let session = MeasurementSession::start(config).expect("session starts on the default devices");
    let result = session.wait().expect("measurement finishes without error");
    assert!(
        result.recorded_input.len() > planned,
        "recorded {} frames, expected more than one second",
        result.recorded_input.len()
    );
}

#[test]
fn cancel_stops_a_running_measurement() {
    let Some((output_uid, input_uid)) = endpoints("cancel_stops_a_running_measurement") else {
        return;
    };
    let session = MeasurementSession::start(short_config(output_uid, input_uid))
        .expect("session starts on the default devices");
    std::thread::sleep(Duration::from_millis(300));
    session.cancel();
    assert!(matches!(session.wait(), Err(MeasureError::Cancelled)));
}

#[test]
fn missing_input_device_is_a_backend_error() {
    install_platform(&PLATFORM);
    let Ok(output_uid) = default_output_uid() else {
        skip(
            "missing_input_device_is_a_backend_error",
            "no default render endpoint",
        );
        return;
    };
    let config = short_config(
        output_uid,
        "{0.0.1.00000000}.{00000000-0000-0000-0000-000000000000}".to_string(),
    );
    let session = MeasurementSession::start(config).expect("the session starts");
    match session.wait() {
        Err(MeasureError::Backend(message)) => assert_eq!(message, "input device not found"),
        other => panic!("expected a backend error, got {other:?}"),
    }
}
