//! A headphone correction boost of +20 dB must never clip. The composite of the
//! correction stage (preamp, bands and automatic headroom) stays at or below
//! 0 dBFS, both analytically and on a full-scale sine run through the stage.

use nf_correction::{
    chain_headroom, CorrectionBank, CorrectionSettings, CorrectionSource, CorrectionStage,
    MAX_CORRECTION_BANDS, MAX_HEADPHONE_CORRECTION_BOOST_DB,
};
use nf_eq::headroom::{composite_peak, HEADROOM_EPSILON_DB};
use nf_eq::{Channel, EqEngine, FilterKind, GlobalEq, ParametricBand};

const SAMPLE_RATES: [u32; 3] = [44_100, 48_000, 96_000];
const QS: [f32; 3] = [0.7, 1.0, 4.0];
/// Full scale plus the headroom margin. A file preamp that exactly cancels the
/// boost leaves the composite at 0 dB, so no headroom is cut, and f32 rounding
/// in the cascade can add a few 1e-3 dB. The margin is what absorbs that.
const FULL_SCALE_LIMIT: f32 = 1.0 + 0.000_577; // 10^(HEADROOM_MARGIN_DB / 20) - 1, rounded up

fn peaking(frequency_hz: f32, gain_db: f32, q: f32) -> ParametricBand {
    ParametricBand {
        enabled: true,
        kind: FilterKind::Peaking,
        frequency_hz,
        gain_db,
        q,
        channel: Channel::Both,
    }
}

fn headphone(bands: Vec<ParametricBand>, preamp_db: f32) -> CorrectionSettings {
    CorrectionSettings {
        enabled: true,
        source: CorrectionSource::Headphone,
        bands,
        preamp_db,
    }
}

/// Log grid from 20 Hz to 20 kHz, the audible range where a boost can sit.
fn frequencies() -> Vec<f32> {
    (0..40)
        .map(|index| 20.0 * 1_000.0_f32.powf(index as f32 / 39.0))
        .collect()
}

/// Analytic composite peak of the stage after its preamp and automatic
/// headroom, in dB. Must be <= 0 for the stage to be safe.
fn headroomed_composite_db(bank: &CorrectionBank, sample_rate: u32) -> f32 {
    let (peak_db, _) = composite_peak(sample_rate, |channel, frequency_hz| {
        bank.preamp_db() + bank.channel_filter_response_db(channel, frequency_hz)
    });
    let eq = EqEngine::new(sample_rate, 2, GlobalEq::default()).expect("flat eq");
    let headroom = chain_headroom(bank, &eq);
    peak_db + headroom.active_db
}

/// Largest absolute sample of a settled full-scale sine through the stage,
/// with the same headroom the desktop and plug-in apply.
fn measured_peak(settings: &CorrectionSettings, sample_rate: u32, frequency_hz: f32) -> f32 {
    let bank = CorrectionBank::from_settings(sample_rate, settings).expect("bank");
    let eq = EqEngine::new(sample_rate, 2, GlobalEq::default()).expect("flat eq");
    let headroom = chain_headroom(&bank, &eq);
    let mut stage = CorrectionStage::with_bank(bank);
    let frames = sample_rate as usize / 4;
    let mut samples = Vec::with_capacity(frames * 2);
    for frame in 0..frames {
        let phase = 2.0 * std::f32::consts::PI * frequency_hz * frame as f32 / sample_rate as f32;
        let sample = phase.sin();
        samples.push(sample);
        samples.push(sample);
    }
    stage
        .process_interleaved_with_headroom(
            &mut samples,
            false,
            headroom.active_db,
            headroom.bypass_db,
        )
        .expect("stage processes");
    // The first half includes the gain ramp; the settled half is what plays.
    samples[frames..]
        .iter()
        .fold(0.0_f32, |peak, sample| peak.max(sample.abs()))
}

#[test]
fn a_single_plus_twenty_band_never_reaches_full_scale() {
    assert_eq!(MAX_HEADPHONE_CORRECTION_BOOST_DB, 20.0);
    // AutoEQ writes a preamp near the largest boost; a hand-made file may write 0.
    for preamp_db in [-20.0, 0.0] {
        for sample_rate in SAMPLE_RATES {
            for q in QS {
                for frequency_hz in frequencies() {
                    let settings = headphone(
                        vec![peaking(frequency_hz, MAX_HEADPHONE_CORRECTION_BOOST_DB, q)],
                        preamp_db,
                    );
                    let bank = CorrectionBank::from_settings(sample_rate, &settings).expect("bank");
                    let composite = headroomed_composite_db(&bank, sample_rate);
                    assert!(
                        composite <= HEADROOM_EPSILON_DB,
                        "preamp {preamp_db}, Q {q}, {frequency_hz} Hz, {sample_rate} Hz: \
                         composite {composite} dB after headroom"
                    );
                    let peak = measured_peak(&settings, sample_rate, frequency_hz);
                    assert!(
                        peak <= FULL_SCALE_LIMIT,
                        "preamp {preamp_db}, Q {q}, {frequency_hz} Hz, {sample_rate} Hz: \
                         sine peak {peak} is above full scale"
                    );
                }
            }
        }
    }
}

#[test]
fn stacked_plus_twenty_bands_at_one_frequency_never_reach_full_scale() {
    // The stage's composite can stack every band on one frequency. The
    // automatic headroom floor must still cover that worst case.
    let stacked: Vec<ParametricBand> = (0..MAX_CORRECTION_BANDS)
        .map(|_| peaking(1_000.0, MAX_HEADPHONE_CORRECTION_BOOST_DB, 1.0))
        .collect();
    let settings = headphone(stacked, 0.0);
    for sample_rate in SAMPLE_RATES {
        let bank = CorrectionBank::from_settings(sample_rate, &settings).expect("bank");
        let composite = headroomed_composite_db(&bank, sample_rate);
        assert!(
            composite <= HEADROOM_EPSILON_DB,
            "{sample_rate} Hz: composite {composite} dB"
        );
        let peak = measured_peak(&settings, sample_rate, 1_000.0);
        assert!(
            peak <= FULL_SCALE_LIMIT,
            "{sample_rate} Hz: sine peak {peak}"
        );
    }
    // The bank's own preamp cancels the stacked cascade peak (about +320 dB)
    // and is not clamped, so the stage plays a safe level without help from the
    // chain headroom, which is 0 dB here.
    let bank = CorrectionBank::from_settings(48_000, &settings).expect("bank");
    assert!(
        bank.preamp_db() < -319.0,
        "bank preamp {}",
        bank.preamp_db()
    );
    let eq = EqEngine::new(48_000, 2, GlobalEq::default()).expect("flat eq");
    assert_eq!(chain_headroom(&bank, &eq).active_db, 0.0);
}
