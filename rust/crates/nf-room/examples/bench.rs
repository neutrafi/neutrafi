//! Offline R0 bench: simulate a room, measure it with an ESS, deconvolve,
//! analyse, design a 16-band peaking correction and print the scorecard.
//!
//! Run with `CARGO_HOME=/tmp/nf-cargo cargo run -p nf-room --example bench`.
//! The room is synthetic, so every number is a self-check rather than a claim
//! about a real listening room.

use nf_room::analysis::{analyze, fractional_octave_smoothing};
use nf_room::design::{design_filter, deviation_metrics, DesignRequest};
use nf_room::image_source::{NoiseSpec, ShoeboxDimensions, ShoeboxRoom, Vec3};
use nf_room::sweep::{Sweep, SweepSpec};
use nf_target::{response_db, TargetParams};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let sample_rate = 48_000_u32;
    let dimensions = ShoeboxDimensions::new(5.0, 4.0, 3.0);
    let source = Vec3::new(1.5, 1.2, 1.1);
    let receiver = Vec3::new(3.2, 2.4, 1.4);
    let rt60_target = 0.4_f64;
    let room = ShoeboxRoom::with_rt60(dimensions, rt60_target, source, receiver, sample_rate)?;

    println!("Neutrafi room R0 bench (synthetic, deterministic)");
    println!(
        "room        {:.1} x {:.1} x {:.1} m, RT60 target {:.2} s, fs {} Hz",
        dimensions.length, dimensions.width, dimensions.height, rt60_target, sample_rate
    );
    println!(
        "geometry    source {:?}, receiver {:?}, direct distance {:.3} m",
        source,
        receiver,
        source.distance(receiver)
    );

    let sweep_spec = SweepSpec {
        start_hz: 20.0,
        end_hz: 20_000.0,
        duration_s: 1.0,
        sample_rate,
        fade_s: 0.01,
    };
    let sweep = Sweep::new(sweep_spec)?;
    println!(
        "excitation  ESS {:.0}-{:.0} Hz, {:.1} s, {} samples, fade {:.0} ms",
        sweep_spec.start_hz,
        sweep_spec.end_hz,
        sweep_spec.duration_s,
        sweep.len(),
        sweep_spec.fade_s * 1_000.0
    );

    let noise = NoiseSpec::new(40.0, 7)?;
    let recording = room.render_sweep(sweep.samples(), Some(noise))?;
    let deconvolution = sweep.deconvolve(&recording)?;
    let analysis = analyze(deconvolution.aligned(), sample_rate)?;

    let expected_delay =
        source.distance(receiver) / nf_room::SPEED_OF_SOUND_M_S * f64::from(sample_rate);
    println!(
        "direct      {:.3} samples ({:.2} ms), expected {:.3} samples, error {:.3} samples",
        analysis.direct.delay_samples,
        analysis.direct.delay_samples / f64::from(sample_rate) * 1_000.0,
        expected_delay,
        analysis.direct.delay_samples - expected_delay
    );
    match analysis.rt60.and_then(|rt60| rt60.rt60_s) {
        Some(measured) => println!(
            "RT60        {:.3} s (target {:.3} s, error {:+.1} %)",
            measured,
            rt60_target,
            (measured - rt60_target) / rt60_target * 100.0
        ),
        None => println!("RT60        not enough decay to fit T20/T30"),
    }
    match analysis.snr_db {
        Some(snr) => println!(
            "SNR         {:.1} dB IR peak-to-floor (recording SNR 40 dB)",
            snr
        ),
        None => println!("SNR         unavailable"),
    }

    let curve = analysis
        .magnitude
        .normalized_log_curve(20.0, 20_000.0, 480, 1_000.0)
        .ok_or("no magnitude curve")?;
    let frequencies: Vec<f64> = curve.iter().map(|(hz, _)| *hz).collect();
    let raw: Vec<f64> = curve.iter().map(|(_, db)| *db).collect();
    let measured = fractional_octave_smoothing(&frequencies, &raw, 3.0)?;
    let target_params = TargetParams {
        bass_db: 3.0,
        tilt_db_at_20k: -3.0,
        treble_db: 0.0,
    };
    let target: Vec<f64> = frequencies
        .iter()
        .map(|hz| response_db(&target_params, *hz))
        .collect();

    let before = deviation_metrics(&frequencies, &measured, &target)?;
    let request = DesignRequest::new(&frequencies, &measured, &target, sample_rate);
    let design = design_filter(&request)?;
    let after = design.deviation;
    println!(
        "deviation   1/3-oct RMS 20-200 Hz {:.2} -> {:.2} dB ({:+.0} %)",
        before.rms_20_200_db,
        after.rms_20_200_db,
        reduction(before.rms_20_200_db, after.rms_20_200_db)
    );
    println!(
        "deviation   1/3-oct RMS 200 Hz-10 kHz {:.2} -> {:.2} dB ({:+.0} %)",
        before.rms_200_10k_db,
        after.rms_200_10k_db,
        reduction(before.rms_200_10k_db, after.rms_200_10k_db)
    );
    println!(
        "deviation   1/3-oct RMS 100-300 Hz {:.2} -> {:.2} dB ({:+.0} %)",
        before.rms_100_300_db,
        after.rms_100_300_db,
        reduction(before.rms_100_300_db, after.rms_100_300_db)
    );
    println!(
        "filter      {} peaking bands, preamp {:.1} dB",
        design.bands.len(),
        design.preamp_db
    );
    for (index, band) in design.bands.iter().enumerate() {
        println!(
            "  {:2}  {:8.2} Hz  {:+.2} dB  Q {:.2}",
            index + 1,
            band.frequency_hz,
            band.gain_db,
            band.q
        );
    }
    let max = design
        .correction_db
        .iter()
        .copied()
        .fold(f64::NEG_INFINITY, f64::max);
    let min = design
        .correction_db
        .iter()
        .copied()
        .fold(f64::INFINITY, f64::min);
    println!(
        "caps        total correction {:+.2} .. {:+.2} dB (limits -12 .. +6 dB)",
        min, max
    );
    Ok(())
}

fn reduction(before: f64, after: f64) -> f64 {
    if before > 0.0 {
        (after - before) / before * 100.0
    } else {
        0.0
    }
}
