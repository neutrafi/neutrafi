//! EQ changes while sound plays: no step, and no clipping ahead of the limiter.

use super::process_fade::{params, prepared, run, RATE};
use crate::{limiter_ceiling_gain, CheckPacket, CheckParams, LiveParams};
use nf_eq::GlobalEq;

/// Largest change between neighbouring frames of the left channel, counting
/// the join with `previous`.
fn largest_step(previous: f32, output: &[f32]) -> f32 {
    let mut last = previous;
    output.iter().step_by(2).fold(0.0_f32, |max, sample| {
        let step = (sample - last).abs();
        last = *sample;
        max.max(step)
    })
}

#[test]
fn a_preamp_change_fades_instead_of_stepping() {
    let mut playing = params(true);
    playing.auto_headroom = false;
    let (mut chain, mut publisher) = prepared(&playing);
    let level = 0.5_f32;
    let input = vec![level; RATE as usize / 5 * 2];
    let settled = run(&mut chain, &input);
    let before = settled[settled.len() - 2];
    assert!((before - level).abs() < 1.0e-4);

    // Same bands, so the filter layout does not change: only the preamp does.
    playing.eq.preamp_db = -12.0;
    publisher.publish(&playing).expect("publish");
    let output = run(&mut chain, &input);
    let after = output[output.len() - 2];
    assert!((after - level * 0.251_19).abs() < 1.0e-4, "{after}");
    // A 10 ms linear fade moves by this much per frame; allow double.
    let allowed = (before - after) / (RATE as f32 / 100.0) * 2.0;
    let step = largest_step(before, &output);
    assert!(step <= allowed, "stepped {step}, allowed {allowed}");
}

/// Third harmonic of a 200 Hz sine at `amplitude` played through `params`,
/// relative to the fundamental, once the chain has settled.
fn distortion(params: &LiveParams, amplitude: f32) -> f64 {
    let (mut chain, _publisher) = prepared(params);
    let input: Vec<f32> = (0..RATE as usize)
        .flat_map(|frame| {
            let t = frame as f32 / RATE as f32;
            let value = amplitude * (2.0 * std::f32::consts::PI * 200.0 * t).sin();
            [value, value]
        })
        .collect();
    let output = run(&mut chain, &input);
    let ceiling = limiter_ceiling_gain(params.limiter_ceiling_dbfs);
    assert!(output.iter().all(|sample| sample.abs() <= ceiling));
    let tone = |hz: f64| {
        let (mut re, mut im) = (0.0, 0.0);
        for (n, sample) in output[RATE as usize..].iter().step_by(2).enumerate() {
            let angle = 2.0 * std::f64::consts::PI * hz * n as f64 / f64::from(RATE);
            re += f64::from(*sample) * angle.cos();
            im += f64::from(*sample) * angle.sin();
        }
        (re * re + im * im).sqrt()
    };
    tone(600.0) / tone(200.0)
}

#[test]
fn an_app_turned_up_past_full_scale_is_limited_not_clipped_by_the_eq() {
    let measured = distortion(&params(true), 4.0);
    assert!(measured < 0.02, "third harmonic {measured}");
}

#[test]
fn a_check_boost_is_limited_not_clipped() {
    let mut playing = params(true);
    playing.eq = GlobalEq::default();
    playing.check = Some(CheckParams {
        curve: None,
        matrix: CheckPacket::IDENTITY,
        offset_db: 6.0,
    });
    let measured = distortion(&playing, 0.9);
    assert!(measured < 0.02, "third harmonic {measured}");
}

#[test]
fn moving_a_band_from_treble_to_bass_does_not_thump() {
    let mut playing = params(true);
    playing.eq.parametric.bands[0].frequency_hz = 10_000.0;
    let (mut chain, mut publisher) = prepared(&playing);
    let input: Vec<f32> = (0..RATE as usize / 2)
        .flat_map(|frame| {
            let t = frame as f32 / RATE as f32;
            let value = 0.2 * (2.0 * std::f32::consts::PI * 9_000.0 * t).sin();
            [value, value]
        })
        .collect();
    run(&mut chain, &input);

    // Another EQ with the same number of bands, now a narrow bass boost.
    playing.eq.parametric.bands[0].frequency_hz = 30.0;
    playing.eq.parametric.bands[0].q = 5.0;
    publisher.publish(&playing).expect("publish");
    let output = run(&mut chain, &input);
    let peak = output.iter().fold(0.0_f32, |max, s| max.max(s.abs()));
    assert!(peak < 0.25, "a 0.2 tone peaked at {peak}");
}
