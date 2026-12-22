//! Neutrafi **Correction** stage.
//!
//! Product signal path: **Apps → Correction → EQ → Safety → Output**. This
//! crate owns the dedicated Correction stage so room and headphone correction
//! never leak into the user's EQ (`nf-eq`).
//!
//! The stage is a per-channel biquad cascade with a conservative automatic
//! preamp/headroom gain derived from the *summed* cascade response, so a
//! designed boost can never push a full-scale signal above 0 dBFS. Parameter
//! changes are published from the control thread as an immutable, fixed-size
//! [`CorrectionBank`] through a lock-free single-producer/single-consumer triple
//! buffer; the audio thread only performs a fixed-size copy and never
//! allocates, locks, logs or computes coefficients.
//!
//! ## A/B level matching
//!
//! Bypass is a listening check, not a second mix. When the stage is bypassed
//! or switched off, it still applies its own preamp/headroom gain but skips
//! the filter cascade. That keeps the corrected and bypassed paths at the same
//! loudness, so an A/B comparison is about the correction and not about a level
//! jump. The stage only rules its own filters: the desktop chain (`nf-live`)
//! also takes the EQ out during a bypass and plays the untouched input while
//! Correction is off.
//!
//! Bypass transitions are ramped over [`BYPASS_CROSSFADE_MS`] instead of
//! switching abruptly; the cascade keeps running during bypass so un-bypassing
//! never starts from stale/zero filter state.

mod bank;
pub mod chain;
mod night;
mod settings;
mod stage;
#[cfg(test)]
mod test_alloc;
mod triple;

/// Minimum supported sample rate, matching `nf_eq::EqEngine`.
pub const MIN_SAMPLE_RATE: u32 = 8_000;
/// Maximum supported sample rate, matching `nf_eq::EqEngine`.
pub const MAX_SAMPLE_RATE: u32 = 384_000;

pub use bank::{
    CorrectionBank, CorrectionPeak, FRACTIONAL_DELAY_LATENCY_SAMPLES, MAX_CORRECTION_STAGES,
};
pub use chain::{chain_headroom, process_chain, with_compare_offset, ChainHeadroom};
pub use night::{night_bands, night_strength, NIGHT_FULL_AT_DB, NIGHT_STAGES};
pub use settings::{
    CorrectionError, CorrectionGainCap, CorrectionSettings, CorrectionSource, MAX_CORRECTION_BANDS,
    MAX_CORRECTION_PREAMP_DB, MAX_HEADPHONE_CORRECTION_BOOST_DB, MAX_ROOM_CORRECTION_BOOST_DB,
    MIN_CORRECTION_PREAMP_DB, MIN_HEADPHONE_CORRECTION_GAIN_DB, MIN_ROOM_CORRECTION_GAIN_DB,
};
pub use stage::{CorrectionStage, BYPASS_CROSSFADE_MS};
pub use triple::{triple_buffer, Consumer, Producer};

#[cfg(test)]
mod tests {
    use super::*;
    use nf_eq::{Channel, FilterKind, ParametricBand};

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

    fn settings(bands: Vec<ParametricBand>) -> CorrectionSettings {
        CorrectionSettings {
            enabled: true,
            source: CorrectionSource::Room,
            bands,
            preamp_db: 0.0,
        }
    }

    #[test]
    fn band_centres_match_the_design_within_half_a_db() {
        let bands = vec![
            peaking(100.0, 4.0, 2.0),
            peaking(1_000.0, -5.0, 2.0),
            peaking(5_000.0, 3.0, 2.0),
        ];
        let bank = CorrectionBank::from_settings(48_000, &settings(bands)).expect("bank");
        // Compare the filter cascade only: the automatic headroom preamp is a
        // separate, documented constant attenuation.
        for (hz, design_db) in [(100.0, 4.0), (1_000.0, -5.0), (5_000.0, 3.0)] {
            let actual = bank.filter_response_db(hz);
            assert!(
                (actual - design_db).abs() < 0.5,
                "{hz} Hz: design {design_db} dB, bank {actual} dB"
            );
        }
    }

    #[test]
    fn preamp_prevents_full_scale_clipping_at_the_max_boost() {
        let bands = vec![
            peaking(60.0, 6.0, 4.0),
            peaking(120.0, 6.0, 4.0),
            peaking(240.0, 5.0, 3.0),
        ];
        let settings = settings(bands);
        let bank = CorrectionBank::from_settings(48_000, &settings).expect("bank");
        assert!(bank.headroom_db() < 0.0);
        assert!(bank.peak_gain_db() >= 6.0);

        let mut stage = CorrectionStage::with_bank(bank);
        let frames = 48_000;
        let mut buffer = vec![0.0_f32; frames * 2];
        for frame in 0..frames {
            let value = (2.0 * std::f32::consts::PI * 60.0 * frame as f32 / 48_000.0).sin();
            buffer[frame * 2] = value;
            buffer[frame * 2 + 1] = value;
        }
        stage
            .process_interleaved(&mut buffer, false)
            .expect("process");
        let peak = buffer
            .iter()
            .fold(0.0_f32, |peak, value| peak.max(value.abs()));
        assert!(peak <= 1.0001, "peak {peak} should stay at or below 0 dBFS");
    }

    #[test]
    fn bypass_crossfade_has_no_step_discontinuity() {
        let mut stage = CorrectionStage::with_bank(
            CorrectionBank::from_settings(48_000, &settings(vec![peaking(100.0, 6.0, 1.0)]))
                .expect("bank"),
        );
        let frames = 9_600;
        let mut buffer = vec![0.0_f32; frames * 2];
        for frame in 0..frames {
            let value = 0.25 * (2.0 * std::f32::consts::PI * 100.0 * frame as f32 / 48_000.0).sin();
            buffer[frame * 2] = value;
            buffer[frame * 2 + 1] = value;
        }
        // Process half active, then toggle bypass in the middle of the block.
        let mut output = Vec::with_capacity(frames);
        let half = frames / 2;
        let mut first = buffer.clone();
        stage
            .process_interleaved(&mut first[..half * 2], false)
            .expect("active");
        output.extend(first[..half * 2].iter().copied());
        stage
            .process_interleaved(&mut buffer[half * 2..], true)
            .expect("bypass");
        output.extend(buffer[half * 2..].iter().copied());

        let max_step = output
            .windows(2)
            .map(|pair| (pair[1] - pair[0]).abs())
            .fold(0.0_f32, f32::max);
        // A 100 Hz sine at 0.5 amplitude (6 dB boost) moves ~0.0065 per
        // sample; the 10 ms ramp adds only a tiny fraction of that. A hard
        // bypass would jump by up to ~0.25 and fail this threshold.
        assert!(max_step < 0.02, "max sample step {max_step}");
    }

    #[test]
    fn bypass_applies_only_the_preamp_for_level_matching() {
        let settings = settings(vec![peaking(1_000.0, 6.0, 1.0)]);
        let bank = CorrectionBank::from_settings(48_000, &settings).expect("bank");
        let preamp = bank.preamp_linear();
        assert!(preamp < 1.0);
        let mut stage = CorrectionStage::with_bank(bank);
        // The stage starts fully wet; let the 10 ms bypass ramp settle first.
        let frames = 1_024;
        let mut buffer = vec![0.0_f32; frames * 2];
        for frame in 0..frames {
            buffer[frame * 2] = if frame % 2 == 0 { 0.5 } else { -0.25 };
            buffer[frame * 2 + 1] = buffer[frame * 2];
        }
        stage
            .process_interleaved(&mut buffer, true)
            .expect("bypass");
        let last = frames - 1;
        let expected = if last % 2 == 0 { 0.5 } else { -0.25 } * preamp;
        assert!((buffer[last * 2] - expected).abs() < 1e-6);
        assert!((buffer[last * 2 + 1] - expected).abs() < 1e-6);
    }

    #[test]
    fn published_bank_is_adopted_by_build_id() {
        let initial = CorrectionBank::from_settings(48_000, &settings(vec![])).expect("flat");
        let (mut producer, mut consumer) = triple_buffer(initial);
        let bank =
            CorrectionBank::from_settings(48_000, &settings(vec![peaking(1_000.0, 3.0, 1.0)]))
                .expect("bank");
        producer.write(bank);
        let published = *consumer.read();
        assert_eq!(published.build_id(), bank.build_id());
        assert_eq!(published.stage_count(), 1);
    }
}
