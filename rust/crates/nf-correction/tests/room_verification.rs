//! Offline verification: a simulated `nf-room` measurement improves in the
//! 100–300 Hz band after it has actually been processed by the Correction
//! stage, not just in the designer's prediction.

use nf_correction::{CorrectionBank, CorrectionSettings, CorrectionSource, CorrectionStage};
use nf_eq::{Channel, FilterKind, ParametricBand};
use nf_room::{
    analyze, design_filter, deviation_metrics, DesignRequest, FilterCaps, ShoeboxDimensions,
    ShoeboxRoom, Vec3,
};
use nf_target::TargetParams;

const SAMPLE_RATE: u32 = 48_000;

fn simulated_impulse() -> Vec<f64> {
    let room = ShoeboxRoom::with_rt60(
        ShoeboxDimensions::new(5.0, 4.0, 3.0),
        0.4,
        Vec3::new(1.5, 1.2, 1.1),
        Vec3::new(3.2, 2.4, 1.4),
        SAMPLE_RATE,
    )
    .expect("simulated room");
    room.simulate().expect("impulse response")
}

#[test]
fn simulated_room_deviation_in_100_300_hz_decreases_through_the_stage() {
    let impulse = simulated_impulse();
    let analysis = analyze(&impulse, SAMPLE_RATE).expect("analysis");
    let curve = analysis
        .magnitude
        .normalized_log_curve(20.0, 20_000.0, 512, 1_000.0)
        .expect("curve");
    let frequencies: Vec<f64> = curve.iter().map(|(hz, _)| *hz).collect();
    let measured: Vec<f64> = curve.iter().map(|(_, db)| *db).collect();

    let target_params = TargetParams {
        bass_db: 3.0,
        tilt_db_at_20k: -3.0,
        treble_db: 0.0,
    };
    let target: Vec<f64> = frequencies
        .iter()
        .map(|hz| nf_target::response_db(&target_params, *hz))
        .collect();
    let before = deviation_metrics(&frequencies, &measured, &target).expect("before metrics");

    let design = design_filter(&DesignRequest {
        frequencies_hz: &frequencies,
        measured_db: &measured,
        target_db: &target,
        sample_rate: SAMPLE_RATE,
        caps: FilterCaps::default(),
    })
    .expect("design");
    assert!(!design.bands.is_empty());

    let settings = CorrectionSettings {
        enabled: true,
        source: CorrectionSource::Room,
        bands: design
            .bands
            .iter()
            .map(|band| ParametricBand {
                enabled: true,
                kind: FilterKind::Peaking,
                frequency_hz: band.frequency_hz as f32,
                gain_db: band.gain_db as f32,
                q: band.q as f32,
                channel: Channel::Both,
            })
            .collect(),
        preamp_db: design.preamp_db as f32,
    };
    let bank = CorrectionBank::from_settings(SAMPLE_RATE, &settings).expect("bank");
    let mut stage = CorrectionStage::with_bank(bank);

    // Run the measured IR through the actual Correction stage.
    let mut interleaved = vec![0.0_f32; impulse.len() * 2];
    for (index, sample) in impulse.iter().enumerate() {
        interleaved[index * 2] = *sample as f32;
        interleaved[index * 2 + 1] = *sample as f32;
    }
    stage
        .process_interleaved(&mut interleaved, false)
        .expect("process");
    let processed: Vec<f64> = interleaved
        .iter()
        .step_by(2)
        .map(|sample| f64::from(*sample))
        .collect();

    let output_analysis = analyze(&processed, SAMPLE_RATE).expect("output analysis");
    let output_curve = output_analysis
        .magnitude
        .normalized_log_curve(20.0, 20_000.0, 512, 1_000.0)
        .expect("output curve");
    let output_measured: Vec<f64> = output_curve.iter().map(|(_, db)| *db).collect();
    let after = deviation_metrics(&frequencies, &output_measured, &target).expect("after metrics");

    assert!(
        after.rms_100_300_db < before.rms_100_300_db,
        "100–300 Hz RMS deviation should fall: before {} dB, after {} dB",
        before.rms_100_300_db,
        after.rms_100_300_db
    );
}
