//! Whole-chain automatic headroom for the desktop live path.
//!
//! The desktop plays **Correction -> EQ ([`nf_eq::EqEngine`]) -> output**. The
//! correction bank's own preamp only covers its cascade, so a boost in the EQ
//! stage (target, user EQ) can still overshoot 0 dBFS. This module measures the
//! composite peak of both played branches, with the same search the plugin uses
//! ([`nf_eq::headroom`]), and gives each branch its own gain:
//!
//! * **active**: correction preamp, correction cascade, then the EQ stage;
//! * **bypass**: correction preamp, then the EQ stage (the cascade is skipped).
//!
//! Each branch is as loud as it can safely be, so switching or holding Compare
//! may change the level. The gains are applied inside the correction stage,
//! before its bypass crossfade, so each gain fades together with its branch and
//! the crossfade never sums to more than either branch's safe peak.
//!
//! A Bypass that takes out the EQ too, and Correction off, need no headroom:
//! the correction preamp never boosts.

use crate::bank::CorrectionBank;
use crate::stage::CorrectionStage;
use nf_eq::headroom::{composite_peak, headroom_gain_db};
use nf_eq::{EqEngine, EqError};

/// Automatic headroom of a whole chain, per played branch, in dB (<= 0).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct ChainHeadroom {
    /// Gain of the active (correction on) branch.
    pub active_db: f32,
    /// Gain of the bypass (Compare held: the EQ without the correction) branch.
    pub bypass_db: f32,
}

impl ChainHeadroom {
    /// The gain of the branch that is heard: bypass when `bypassed`.
    pub fn heard_db(&self, bypassed: bool) -> f32 {
        if bypassed {
            self.bypass_db
        } else {
            self.active_db
        }
    }
}

/// Measure the whole-chain automatic headroom of a correction bank followed by
/// an EQ engine. Control-thread only: the search allocates a grid and calls
/// the response many times.
///
/// The correction preamp is part of both branches, as it is what the stage
/// actually plays. Per-channel stages are counted only on their own channel.
pub fn chain_headroom(correction: &CorrectionBank, eq: &EqEngine) -> ChainHeadroom {
    let sample_rate = correction.sample_rate();
    let preamp_db = correction.preamp_db();
    let (active_peak_db, _) = composite_peak(sample_rate, |channel, frequency_hz| {
        preamp_db
            + correction.channel_filter_response_db(channel, frequency_hz)
            + eq.channel_response_db(channel, frequency_hz)
    });
    let (bypass_peak_db, _) = composite_peak(sample_rate, |channel, frequency_hz| {
        preamp_db + eq.channel_response_db(channel, frequency_hz)
    });
    ChainHeadroom {
        active_db: headroom_gain_db(active_peak_db),
        bypass_db: headroom_gain_db(bypass_peak_db),
    }
}

/// Fold the Listen-step compare offset into the branch gains. `offset_db` is
/// the gain the bypass (uncorrected) branch needs to play as loud as the
/// active (corrected) one, so the bypass gain ends exactly that far from the
/// active one, whatever headroom each branch asked for. Neither gain rises
/// above its headroom: the louder branch is turned down instead of boosting
/// the quieter one. Zero means that no comparison runs.
pub fn with_compare_offset(headroom: ChainHeadroom, offset_db: f32) -> ChainHeadroom {
    if offset_db == 0.0 {
        return headroom;
    }
    ChainHeadroom {
        active_db: headroom.active_db.min(headroom.bypass_db - offset_db),
        bypass_db: headroom.bypass_db.min(headroom.active_db + offset_db),
    }
}

/// One audio block through the desktop chain, in the product order:
/// Correction (with per-branch headroom) -> EQ engine. `samples` is
/// interleaved stereo and is processed in place.
///
/// With zero headroom on both branches the output is bit-identical to running
/// the correction stage and the engine alone.
pub fn process_chain(
    correction: &mut CorrectionStage,
    eq: &mut EqEngine,
    headroom: ChainHeadroom,
    bypassed: bool,
    samples: &mut [f32],
) -> Result<(), EqError> {
    // The correction stage works on the same buffer and only rejects odd
    // lengths, which the engine rejects too.
    let _ = correction.process_interleaved_with_headroom(
        samples,
        bypassed,
        headroom.active_db,
        headroom.bypass_db,
    );
    eq.process_interleaved(samples)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::settings::{CorrectionSettings, CorrectionSource};
    use nf_eq::{
        Channel, FilterKind, GlobalEq, ParametricBand, GRAPHIC_BAND_COUNT, GRAPHIC_FREQUENCIES_HZ,
        MAX_GRAPHIC_GAIN_DB,
    };
    use std::f64::consts::PI;

    const SAMPLE_RATES: [u32; 3] = [44_100, 48_000, 96_000];

    /// The correction limits as the code enforces them.
    const CORRECTION_MIN_DB: f32 = crate::MIN_ROOM_CORRECTION_GAIN_DB;
    const CORRECTION_MAX_DB: f32 = crate::MAX_ROOM_CORRECTION_BOOST_DB;

    fn correction_bank(sample_rate: u32, gains: &[f32; GRAPHIC_BAND_COUNT]) -> CorrectionBank {
        let bands = gains
            .iter()
            .enumerate()
            .map(|(index, gain)| ParametricBand {
                enabled: true,
                kind: FilterKind::Peaking,
                frequency_hz: GRAPHIC_FREQUENCIES_HZ[index],
                gain_db: *gain,
                q: 1.0,
                channel: Channel::Both,
            })
            .collect();
        let settings = CorrectionSettings {
            enabled: true,
            source: CorrectionSource::Headphone,
            bands,
            preamp_db: 0.0,
        };
        CorrectionBank::from_settings(sample_rate, &settings).expect("correction bank")
    }

    fn eq_engine(sample_rate: u32, gains: &[f32; GRAPHIC_BAND_COUNT]) -> EqEngine {
        let mut eq = GlobalEq::default();
        eq.graphic.bands_db = gains.to_vec();
        EqEngine::new(sample_rate, 2, eq).expect("EQ engine")
    }

    /// Full-scale sine through the desktop chain, processed in two halves with
    /// the same state. Returns the block peak, the settled (second half) peak,
    /// and the hard-clip count of the settled half. The clip count in the
    /// settled half is the proof that headroom alone holds the chain under full
    /// scale. Filter start-up transients in the first milliseconds can still
    /// touch the clip; those are counted separately and reported, not asserted.
    struct ChainRun {
        block_peak: f32,
        settled_peak: f32,
        settled_clips: u64,
        transient_clips: u64,
    }

    fn chain_sine(
        correction: &CorrectionBank,
        eq: &EqEngine,
        headroom: ChainHeadroom,
        bypassed: bool,
        frequency_hz: f32,
    ) -> ChainRun {
        let sr = f64::from(correction.sample_rate());
        let length = (0.3 * sr) as usize;
        let half = length / 2;
        let mut buffer = vec![0.0_f32; length * 2];
        for n in 0..length {
            let value = (2.0 * PI * f64::from(frequency_hz) * n as f64 / sr).sin() as f32;
            buffer[2 * n] = value;
            buffer[2 * n + 1] = value;
        }
        let mut stage = CorrectionStage::with_bank(*correction);
        let mut engine = eq.clone();
        stage.snap_headroom(headroom.active_db, headroom.bypass_db);
        let (first, second) = buffer.split_at_mut(half * 2);
        process_chain(&mut stage, &mut engine, headroom, bypassed, first).expect("process");
        let transient_clips = engine.clipped_samples();
        process_chain(&mut stage, &mut engine, headroom, bypassed, second).expect("process");
        let settled_clips = engine.clipped_samples() - transient_clips;
        let peak_of = |range: std::ops::Range<usize>| {
            buffer[range.start * 2..range.end * 2]
                .iter()
                .fold(0.0_f32, |max, v| max.max(v.abs()))
        };
        ChainRun {
            block_peak: peak_of(0..length),
            settled_peak: peak_of(half..length),
            settled_clips,
            transient_clips,
        }
    }

    struct StressCase {
        name: &'static str,
        correction_db: [f32; GRAPHIC_BAND_COUNT],
        eq_db: [f32; GRAPHIC_BAND_COUNT],
    }

    fn stress_cases() -> Vec<StressCase> {
        let target = nf_target::TargetParams {
            bass_db: nf_target::MAX_BASS_DB,
            tilt_db_at_20k: nf_target::MIN_TILT_DB,
            treble_db: 0.0,
        };
        let user_db = [-4.0, -2.0, 0.0, 0.0, 2.0, 4.0, 3.0, 0.0, -3.0, -6.0];
        let realistic_eq = core::array::from_fn(|index| {
            let target_db =
                nf_target::response_db(&target, f64::from(GRAPHIC_FREQUENCIES_HZ[index])) as f32;
            (target_db + user_db[index]).clamp(-MAX_GRAPHIC_GAIN_DB, MAX_GRAPHIC_GAIN_DB)
        });
        vec![
            StressCase {
                name: "max boost at every centre",
                correction_db: [CORRECTION_MAX_DB; GRAPHIC_BAND_COUNT],
                eq_db: [MAX_GRAPHIC_GAIN_DB; GRAPHIC_BAND_COUNT],
            },
            StressCase {
                name: "max cut at every centre",
                correction_db: [CORRECTION_MIN_DB; GRAPHIC_BAND_COUNT],
                eq_db: [-MAX_GRAPHIC_GAIN_DB; GRAPHIC_BAND_COUNT],
            },
            StressCase {
                name: "alternating +max/-max",
                correction_db: core::array::from_fn(|i| {
                    if i % 2 == 0 {
                        CORRECTION_MAX_DB
                    } else {
                        CORRECTION_MIN_DB
                    }
                }),
                eq_db: core::array::from_fn(|i| {
                    if i % 2 == 0 {
                        MAX_GRAPHIC_GAIN_DB
                    } else {
                        -MAX_GRAPHIC_GAIN_DB
                    }
                }),
            },
            StressCase {
                name: "room cut 62 Hz + boost 8 kHz with strong target and user EQ",
                correction_db: [-4.0, -12.0, -3.0, 0.0, -1.5, -1.0, 1.0, 2.5, 6.0, -2.0],
                eq_db: realistic_eq,
            },
        ]
    }

    /// Log sweep over the ISO centres, a 1/12-octave grid and the branch's own
    /// composite peak, in the same spirit as the plugin's sweep.
    fn sweep_frequencies(sample_rate: u32, peak_hz: f32) -> Vec<f32> {
        let top_hz = sample_rate as f32 * 0.5 * 0.99;
        let mut frequencies: Vec<f32> = GRAPHIC_FREQUENCIES_HZ.to_vec();
        let mut step = 0_u32;
        loop {
            let frequency_hz = 10.0 * 2.0_f32.powf(step as f32 / 12.0);
            if frequency_hz > top_hz {
                break;
            }
            frequencies.push(frequency_hz);
            step += 1;
        }
        frequencies.push(peak_hz);
        frequencies
    }

    /// Composite peak of one branch, found with the shared search.
    fn branch_peak_hz(correction: &CorrectionBank, eq: &EqEngine, bypass: bool) -> f32 {
        let preamp_db = correction.preamp_db();
        composite_peak(correction.sample_rate(), |channel, frequency_hz| {
            let eq_db = eq.channel_response_db(channel, frequency_hz);
            if bypass {
                preamp_db + eq_db
            } else {
                preamp_db + correction.channel_filter_response_db(channel, frequency_hz) + eq_db
            }
        })
        .1
    }

    #[test]
    fn headroom_is_zero_for_a_flat_chain() {
        let correction = correction_bank(48_000, &[0.0; GRAPHIC_BAND_COUNT]);
        let eq = eq_engine(48_000, &[0.0; GRAPHIC_BAND_COUNT]);
        assert_eq!(chain_headroom(&correction, &eq), ChainHeadroom::default());
    }

    #[test]
    fn eq_boost_alone_is_covered_by_headroom() {
        // No correction at all: a +12 dB target and user boost must still be
        // cancelled by the whole-chain headroom, on both branches.
        for sample_rate in SAMPLE_RATES {
            let correction = correction_bank(sample_rate, &[0.0; GRAPHIC_BAND_COUNT]);
            let eq = eq_engine(sample_rate, &[MAX_GRAPHIC_GAIN_DB; GRAPHIC_BAND_COUNT]);
            let head = chain_headroom(&correction, &eq);
            assert!(head.active_db < -6.0, "{sample_rate} Hz: {head:?}");
            assert!(head.bypass_db < -6.0, "{sample_rate} Hz: {head:?}");
            let peak_hz = branch_peak_hz(&correction, &eq, false);
            let mut worst = 0.0_f32;
            for frequency in sweep_frequencies(sample_rate, peak_hz) {
                let run = chain_sine(&correction, &eq, head, false, frequency);
                assert_eq!(run.settled_clips, 0, "{sample_rate} Hz: hard clip engaged");
                worst = worst.max(run.settled_peak);
            }
            assert!(
                worst <= 1.0 + 1e-5,
                "{sample_rate} Hz: settles at {} dBFS",
                20.0 * worst.log10()
            );
        }
    }

    #[test]
    fn a_comparison_plays_both_branches_at_the_matched_level() {
        // A room correction that boosts, with an EQ that cuts there: the
        // corrected branch needs headroom that the original does not.
        let boost = [0.0, 6.0, 6.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0];
        let eq_db = [0.0, 2.0, 4.0, 0.0, 0.0, 0.0, 0.0, 0.0, 3.0, 0.0];
        let auto = chain_headroom(&correction_bank(48_000, &boost), &eq_engine(48_000, &eq_db));
        assert!(auto.bypass_db - auto.active_db > 3.0, "{auto:?}");
        let swapped = ChainHeadroom {
            active_db: auto.bypass_db,
            bypass_db: auto.active_db,
        };
        for headroom in [auto, swapped] {
            for offset_db in [-9.0_f32, -1.2, 0.8, 9.0] {
                let matched = with_compare_offset(headroom, offset_db);
                let difference = matched.bypass_db - matched.active_db;
                assert!(
                    (difference - offset_db).abs() < 1e-4,
                    "{offset_db} dB: {matched:?}"
                );
                assert!(matched.active_db <= headroom.active_db);
                assert!(matched.bypass_db <= headroom.bypass_db);
            }
            assert_eq!(with_compare_offset(headroom, 0.0), headroom);
        }
    }

    #[test]
    fn auto_off_is_bit_identical_to_the_previous_chain() {
        // With zero headroom the output must equal the correction stage
        // followed by the engine, bit for bit: the off switch is exact.
        let gains = [4.0, 2.0, 0.0, 2.0, -0.5, -3.0, 1.0, -0.5, 0.5, 1.0];
        let correction = correction_bank(
            48_000,
            &[-4.0, -2.5, -1.0, 0.0, 1.5, 2.5, 1.0, -1.5, -3.0, -4.5],
        );
        let eq = eq_engine(48_000, &gains);
        let input: Vec<f32> = (0..2_000).map(|n| 0.5 * (n as f32 * 0.01).sin()).collect();

        let mut expected = input.clone();
        let mut stage = CorrectionStage::with_bank(correction);
        let mut engine = eq.clone();
        stage.process_interleaved(&mut expected, false).unwrap();
        engine.process_interleaved(&mut expected).unwrap();

        let mut actual = input.clone();
        let mut stage = CorrectionStage::with_bank(correction);
        let mut engine = eq;
        process_chain(
            &mut stage,
            &mut engine,
            ChainHeadroom::default(),
            false,
            &mut actual,
        )
        .unwrap();
        let bits = |v: &[f32]| v.iter().map(|x| x.to_bits()).collect::<Vec<_>>();
        assert_eq!(bits(&actual), bits(&expected));
    }

    #[test]
    fn headroom_gain_ramps_without_steps() {
        let bank = correction_bank(48_000, &[0.0; GRAPHIC_BAND_COUNT]);
        let latency = bank.latency_samples();
        assert_eq!(latency, 0, "a bank without speaker delay has no latency");
        let mut stage = CorrectionStage::with_bank(bank);
        let mut buffer = vec![0.5_f32; 4_800 * 2];
        stage
            .process_interleaved_with_headroom(&mut buffer, false, -6.0, -6.0)
            .unwrap();
        let target = 0.5 * 10.0_f32.powf(-6.0 / 20.0);
        // Skip the bank's latency before measuring the ramp.
        let mut previous: Option<f32> = None;
        let mut largest_step = 0.0_f32;
        for frame in buffer.as_chunks::<2>().0.iter().skip(latency) {
            if let Some(previous) = previous {
                largest_step = largest_step.max((frame[0] - previous).abs());
            }
            previous = Some(frame[0]);
        }
        assert!(
            largest_step <= 0.5 / 480.0 + 1e-6,
            "stepped by {largest_step}"
        );
        let settled = previous.expect("a frame");
        assert!((settled - target).abs() < 1e-4, "settled at {settled}");
    }

    /// Every stress case, rate and played branch, each with its own headroom:
    /// the settled output must stay at or below 0 dBFS and the engine's hard
    /// clip must never engage. Run with `--release`; the debug sweep is too slow.
    #[test]
    #[cfg_attr(debug_assertions, ignore = "heavy sweep; run with --release")]
    fn stress_chain_headroom_keeps_every_branch_at_or_below_full_scale() {
        for case in stress_cases() {
            for sample_rate in SAMPLE_RATES {
                let correction = correction_bank(sample_rate, &case.correction_db);
                let eq = eq_engine(sample_rate, &case.eq_db);
                let head = chain_headroom(&correction, &eq);
                assert!(
                    head.active_db > -48.0 && head.bypass_db > -48.0,
                    "{}: headroom hit the floor",
                    case.name
                );
                for (name, bypassed) in [("active", false), ("bypass", true)] {
                    let applied = head.heard_db(bypassed);
                    let peak_hz = branch_peak_hz(&correction, &eq, bypassed);
                    let mut worst_settled = 0.0_f32;
                    let mut worst_block = 0.0_f32;
                    let mut clips = 0_u64;
                    let mut transients = 0_u64;
                    for frequency in sweep_frequencies(sample_rate, peak_hz) {
                        let run = chain_sine(&correction, &eq, head, bypassed, frequency);
                        worst_settled = worst_settled.max(run.settled_peak);
                        worst_block = worst_block.max(run.block_peak);
                        clips += run.settled_clips;
                        transients += run.transient_clips;
                    }
                    eprintln!(
                        "{:<60} {:>6} Hz  {:<6}  applied {:>7.2} dB  settled {:>8.4} dBFS  block {:>8.4} dBFS  settled clips {}  start-up clips {}",
                        case.name, sample_rate, name, applied,
                        20.0 * worst_settled.log10(), 20.0 * worst_block.log10(), clips, transients
                    );
                    assert!(
                        worst_settled <= 1.0 + 1e-5,
                        "{}, {sample_rate} Hz, {name}: settled {} dBFS",
                        case.name,
                        20.0 * worst_settled.log10()
                    );
                    if applied < -1.0e-3 {
                        assert!(
                            worst_settled > 0.994,
                            "{}, {sample_rate} Hz, {name}: headroom {applied} dB is over-cautious, settled {} dBFS",
                            case.name,
                            20.0 * worst_settled.log10()
                        );
                    }
                    assert_eq!(
                        clips, 0,
                        "{}, {sample_rate} Hz, {name}: hard clip engaged",
                        case.name
                    );
                }
            }
        }
    }

    /// Toggling the bypass crossfades each branch with its own headroom gain. A
    /// full-scale sine at the peak of either branch, through repeated toggles,
    /// must never exceed 0 dBFS plus the 0.25 dB start-up tolerance, and the
    /// hard clip must stay out of it once the filters are settled.
    #[test]
    fn switching_branches_never_overshoots() {
        let limit = 10.0_f32.powf(0.25 / 20.0);
        for case in stress_cases() {
            for sample_rate in SAMPLE_RATES {
                let correction = correction_bank(sample_rate, &case.correction_db);
                let eq = eq_engine(sample_rate, &case.eq_db);
                let head = chain_headroom(&correction, &eq);
                for bypass_peak in [false, true] {
                    let frequency = branch_peak_hz(&correction, &eq, bypass_peak);
                    let sr = f64::from(sample_rate);
                    let chunk = (0.05 * sr) as usize;
                    let mut stage = CorrectionStage::with_bank(correction);
                    let mut engine = eq.clone();
                    stage.snap_headroom(head.active_db, head.bypass_db);
                    let mut sample_index = 0_usize;
                    let mut worst = 0.0_f32;
                    for toggle in 0..8 {
                        let mut buffer = vec![0.0_f32; chunk * 2];
                        for n in 0..chunk {
                            let t = (sample_index + n) as f64 / sr;
                            let v = (2.0 * PI * f64::from(frequency) * t).sin() as f32;
                            buffer[2 * n] = v;
                            buffer[2 * n + 1] = v;
                        }
                        sample_index += chunk;
                        process_chain(&mut stage, &mut engine, head, toggle % 2 == 1, &mut buffer)
                            .expect("process");
                        // The first chunk is the filter start-up transient.
                        if toggle > 0 {
                            worst = buffer.iter().fold(worst, |m, v| m.max(v.abs()));
                        }
                    }
                    eprintln!(
                        "switch {:<60} {:>6} Hz  at {} peak  worst {:>8.4} dBFS",
                        case.name,
                        sample_rate,
                        if bypass_peak { "bypass" } else { "active" },
                        20.0 * worst.log10()
                    );
                    assert!(
                        worst <= limit,
                        "{}, {sample_rate} Hz: switching overshoots to {} dBFS",
                        case.name,
                        20.0 * worst.log10()
                    );
                }
            }
        }
    }
}
