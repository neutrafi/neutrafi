//! The audio-path scalar helpers on their own: step toward a target, dB to
//! gain, subnormal and non-finite containment, sample-rate validation, and the
//! crossfade ramp length. Pure functions, no audio device.

use crate::processor::monitor::{
    approach, crossfade_step, db_to_gain, finalize, flush_subnormal, next_build_id, sanitize,
    validate_sample_rate,
};

#[test]
fn approach_steps_by_at_most_the_step_and_stops_on_the_target() {
    assert_eq!(approach(0.0, 1.0, 0.3), 0.3);
    assert_eq!(approach(0.9, 1.0, 0.3), 1.0, "never overshoots upward");
    assert_eq!(approach(0.5, 0.0, 0.2), 0.3);
    assert_eq!(approach(-0.1, 0.0, 1.0), 0.0, "never overshoots downward");
    assert_eq!(approach(0.4, 0.4, 0.1), 0.4, "already there");
}

#[test]
fn db_to_gain_maps_decibels_and_treats_non_finite_as_unity() {
    assert_eq!(db_to_gain(0.0), 1.0);
    assert!((db_to_gain(-6.020_6) - 0.5).abs() < 1e-4);
    assert!((db_to_gain(20.0) - 10.0).abs() < 1e-9);
    assert_eq!(db_to_gain(f32::NAN), 1.0);
    assert_eq!(db_to_gain(f32::INFINITY), 1.0);
}

#[test]
fn subnormal_values_are_flushed_to_zero_on_both_paths() {
    let subnormal = f64::MIN_POSITIVE / 2.0;
    assert_eq!(flush_subnormal(subnormal), 0.0);
    assert_eq!(flush_subnormal(0.5), 0.5);

    let subnormal_f32 = f32::MIN_POSITIVE / 2.0;
    assert_eq!(sanitize(subnormal_f32), 0.0);
    assert_eq!(sanitize(0.25), 0.25);
    assert_eq!(sanitize(-0.25), -0.25);
}

#[test]
fn non_finite_inputs_become_silence_before_they_reach_filter_state() {
    assert_eq!(sanitize(f32::NAN), 0.0);
    assert_eq!(sanitize(f32::NEG_INFINITY), 0.0);
    assert_eq!(finalize(f64::NAN), 0.0);
    assert_eq!(finalize(f64::INFINITY), 0.0);
    assert_eq!(
        finalize(1e300),
        0.0,
        "a finite value too large for f32 is silence"
    );
    assert_eq!(finalize(0.5), 0.5);
    assert_eq!(finalize(f64::MIN_POSITIVE / 2.0), 0.0);
}

#[test]
fn sample_rates_outside_the_supported_range_are_rejected() {
    assert!(validate_sample_rate(48_000).is_ok());
    assert!(matches!(
        validate_sample_rate(0),
        Err(nf_eq::EqError::InvalidSampleRate(0))
    ));
    assert!(matches!(
        validate_sample_rate(u32::MAX),
        Err(nf_eq::EqError::InvalidSampleRate(_))
    ));
}

#[test]
fn crossfade_ramp_spans_the_bypass_crossfade_time() {
    // 10 ms at 48 kHz is 480 samples, so one step covers 1/480 of the fade.
    assert!((crossfade_step(48_000) - 1.0 / 480.0).abs() < 1e-9);
    // At a rate where 10 ms is under one sample the ramp still moves.
    assert_eq!(crossfade_step(1), 1.0);
}

#[test]
fn build_ids_strictly_increase() {
    let first = next_build_id();
    let second = next_build_id();

    assert!(second > first);
}
