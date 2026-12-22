//! End-to-end R0 measurement-chain test: simulate a room, play an ESS,
//! deconvolve, analyse, design a correction and check the scorecard.

use nf_room::analysis::{analyze, fractional_octave_smoothing, magnitude_spectrum};
use nf_room::design::{design_filter, deviation_metrics, DesignRequest};
use nf_room::image_source::{NoiseSpec, ShoeboxDimensions, ShoeboxRoom, Vec3};
use nf_room::sweep::{Sweep, SweepSpec};
use nf_target::{response_db, TargetParams};

#[test]
fn synthetic_measurement_chain_recovers_and_reduces_deviation() {
    let sample_rate = 48_000_u32;
    let dimensions = ShoeboxDimensions::new(5.0, 4.0, 3.0);
    let source = Vec3::new(1.5, 1.2, 1.1);
    let receiver = Vec3::new(3.2, 2.4, 1.4);
    let room = ShoeboxRoom::with_rt60(dimensions, 0.4, source, receiver, sample_rate)
        .expect("synthetic room");
    let sweep = Sweep::new(SweepSpec {
        duration_s: 1.0,
        ..SweepSpec::default()
    })
    .expect("sweep");
    let recording = room
        .render_sweep(
            sweep.samples(),
            Some(NoiseSpec::new(40.0, 7).expect("noise")),
        )
        .expect("render");
    let deconvolution = sweep.deconvolve(&recording).expect("deconvolve");
    let analysis = analyze(deconvolution.aligned(), sample_rate).expect("analysis");

    let expected_delay =
        source.distance(receiver) / nf_room::SPEED_OF_SOUND_M_S * f64::from(sample_rate);
    assert!(
        (analysis.direct.delay_samples - expected_delay).abs() < 0.5,
        "direct delay {} vs expected {expected_delay}",
        analysis.direct.delay_samples
    );
    let measured_rt60 = analysis.rt60.and_then(|rt60| rt60.rt60_s).expect("RT60");
    assert!(
        (measured_rt60 - 0.4).abs() / 0.4 <= 0.10,
        "RT60 {measured_rt60} s vs 0.4 s"
    );
    assert!(analysis.snr_db.expect("SNR") > 20.0);

    let curve = analysis
        .magnitude
        .normalized_log_curve(20.0, 20_000.0, 240, 1_000.0)
        .expect("magnitude curve");
    let frequencies: Vec<f64> = curve.iter().map(|(hz, _)| *hz).collect();
    let raw: Vec<f64> = curve.iter().map(|(_, db)| *db).collect();
    let measured = fractional_octave_smoothing(&frequencies, &raw, 3.0).expect("smoothing");
    let target_params = TargetParams {
        bass_db: 3.0,
        tilt_db_at_20k: -3.0,
        treble_db: 0.0,
    };
    let target: Vec<f64> = frequencies
        .iter()
        .map(|hz| response_db(&target_params, *hz))
        .collect();
    let before = deviation_metrics(&frequencies, &measured, &target).expect("before");
    let design = design_filter(&DesignRequest::new(
        &frequencies,
        &measured,
        &target,
        sample_rate,
    ))
    .expect("design");
    let after = design.deviation;
    assert!(
        after.rms_100_300_db <= before.rms_100_300_db * 0.70,
        "deviation {:.2} -> {:.2} dB",
        before.rms_100_300_db,
        after.rms_100_300_db
    );
    assert!(design.bands.len() <= 16);
    assert!(design
        .bands
        .iter()
        .all(|band| band.gain_db >= -12.0 - 1e-6 && band.gain_db <= 6.0 + 1e-6));
    assert!(design
        .correction_db
        .iter()
        .all(|value| *value >= -12.0 - 1e-6 && *value <= 6.0 + 1e-6));
}

#[test]
fn a_flat_system_measured_with_the_sweep_draws_flat_to_both_ends_of_the_chart() {
    for sample_rate in [44_100, 48_000, 96_000] {
        let sweep = Sweep::new(SweepSpec {
            sample_rate,
            ..SweepSpec::default()
        })
        .expect("sweep");
        let mut recording = vec![0.0; sample_rate as usize / 2];
        recording.extend_from_slice(sweep.samples());
        recording.resize(recording.len() + sample_rate as usize, 0.0);
        let ir = sweep.deconvolve(&recording).expect("deconvolution");
        let spectrum = magnitude_spectrum(ir.aligned(), sample_rate).expect("spectrum");
        let curve = spectrum
            .smoothed_log_curve(20.0, 20_000.0, 192, 6.0, 1_000.0)
            .expect("curve");
        for (hz, db) in curve {
            assert!(db.abs() < 0.3, "{sample_rate}: {hz:.0} Hz reads {db:.2} dB");
        }
    }
}
