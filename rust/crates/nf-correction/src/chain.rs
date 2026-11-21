//! Whole-chain automatic headroom for the desktop live path.
//!
//! The desktop plays **Correction -> tone ([`nf_eq::EqEngine`]) -> output**. The
//! correction bank's own preamp only covers its cascade, so a boost in the tone
//! stage (target, user EQ) can still overshoot 0 dBFS. This module measures the
//! composite peak of both played branches, with the same search the plugin uses
//! ([`nf_eq::headroom`]), and applies one shared gain to both:
//!
//! * **active**: correction preamp, correction cascade, then the tone stage;
//! * **bypass**: correction preamp, then the tone stage (the cascade is skipped).
//!
//! The shared gain is the deeper of the two cuts. Hold-to-bypass and the
//! Correction switch therefore keep the level difference the correction makes,
//! with or without headroom. The gain sits between the correction stage and the
//! tone engine, so the engine's hard clip only ever sees the headroomed signal
//! and stays a last-resort safety net.

use crate::bank::CorrectionBank;
use crate::stage::{CorrectionStage, BYPASS_CROSSFADE_MS};
use nf_eq::headroom::{composite_peak, headroom_gain_db};
use nf_eq::{EqEngine, EqError};

/// Automatic headroom of a whole chain, in dB (<= 0).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct ChainHeadroom {
    /// Cut that the active branch needs on its own.
    pub active_db: f32,
    /// Cut that the bypass branch needs on its own.
    pub bypass_db: f32,
    /// The shared gain actually applied: the deeper of the two.
    pub applied_db: f32,
}

/// Measure the whole-chain automatic headroom of a correction bank followed by
/// a tone engine. Control-thread only: the search allocates a grid and calls
/// the response many times.
///
/// The correction preamp is part of both branches, as it is what the stage
/// actually plays. Per-channel stages are counted only on their own channel.
pub fn chain_headroom(correction: &CorrectionBank, tone: &EqEngine) -> ChainHeadroom {
    let sample_rate = correction.sample_rate();
    let preamp_db = correction.preamp_db();
    let (active_peak_db, _) = composite_peak(sample_rate, |channel, frequency_hz| {
        preamp_db
            + correction.channel_filter_response_db(channel, frequency_hz)
            + tone.channel_response_db(channel, frequency_hz)
    });
    let (bypass_peak_db, _) = composite_peak(sample_rate, |channel, frequency_hz| {
        preamp_db + tone.channel_response_db(channel, frequency_hz)
    });
    let active_db = headroom_gain_db(active_peak_db);
    let bypass_db = headroom_gain_db(bypass_peak_db);
    ChainHeadroom {
        active_db,
        bypass_db,
        applied_db: active_db.min(bypass_db),
    }
}

/// Smoothed linear gain for the shared headroom. The target is set from the
/// control thread through an atomic; the audio thread only calls
/// [`apply_interleaved`](Self::apply_interleaved), which never allocates.
#[derive(Clone, Debug)]
pub struct HeadroomRamp {
    current: f32,
    step: f32,
}

impl HeadroomRamp {
    /// A ramp at unity gain, moving over [`BYPASS_CROSSFADE_MS`].
    pub fn new(sample_rate: u32) -> Self {
        let samples = (sample_rate as f32 * BYPASS_CROSSFADE_MS / 1_000.0).max(1.0);
        Self {
            current: 1.0,
            step: 1.0 / samples,
        }
    }

    /// Jump to `applied_db` without ramping. Used when the stream starts.
    pub fn snap(&mut self, applied_db: f32) {
        self.current = db_to_gain(applied_db);
    }

    /// Current linear gain.
    pub fn current(&self) -> f32 {
        self.current
    }

    /// Multiply interleaved samples by the ramped gain, moving toward the
    /// target `applied_db` by at most one ramp step per frame.
    pub fn apply_interleaved(&mut self, samples: &mut [f32], channels: usize, applied_db: f32) {
        let target = db_to_gain(applied_db);
        if channels == 0 {
            return;
        }
        for frame in samples.chunks_exact_mut(channels) {
            self.current = approach(self.current, target, self.step);
            for sample in frame {
                *sample *= self.current;
            }
        }
    }
}

/// One audio block through the desktop chain, in the product order:
/// Correction -> whole-chain headroom -> tone engine. `samples` is interleaved
/// stereo and is processed in place.
///
/// With `applied_db == 0` the headroom gain is exactly 1.0 and the output is
/// bit-identical to running the correction stage and the engine alone.
pub fn process_chain(
    correction: &mut CorrectionStage,
    tone: &mut EqEngine,
    ramp: &mut HeadroomRamp,
    applied_db: f32,
    bypassed: bool,
    samples: &mut [f32],
) -> Result<(), EqError> {
    // The correction stage works on the same buffer and only rejects odd
    // lengths, which the engine rejects too.
    let _ = correction.process_interleaved(samples, bypassed);
    ramp.apply_interleaved(samples, 2, applied_db);
    tone.process_interleaved(samples)
}

#[inline]
fn approach(current: f32, target: f32, step: f32) -> f32 {
    if current < target {
        (current + step).min(target)
    } else if current > target {
        (current - step).max(target)
    } else {
        current
    }
}

fn db_to_gain(db: f32) -> f32 {
    if db.is_finite() {
        10.0_f32.powf(db / 20.0)
    } else {
        1.0
    }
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
    const CORRECTION_MIN_DB: f32 = crate::MIN_CORRECTION_GAIN_DB;
    const CORRECTION_MAX_DB: f32 = crate::MAX_CORRECTION_BOOST_DB;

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

    fn tone_engine(sample_rate: u32, gains: &[f32; GRAPHIC_BAND_COUNT]) -> EqEngine {
        let mut eq = GlobalEq::default();
        eq.graphic.bands_db = gains.to_vec();
        EqEngine::new(sample_rate, 2, eq).expect("tone engine")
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
        tone: &EqEngine,
        applied_db: f32,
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
        let mut engine = tone.clone();
        let mut ramp = HeadroomRamp::new(correction.sample_rate());
        ramp.snap(applied_db);
        let (first, second) = buffer.split_at_mut(half * 2);
        process_chain(
            &mut stage,
            &mut engine,
            &mut ramp,
            applied_db,
            bypassed,
            first,
        )
        .expect("process");
        let transient_clips = engine.clipped_samples();
        process_chain(
            &mut stage,
            &mut engine,
            &mut ramp,
            applied_db,
            bypassed,
            second,
        )
        .expect("process");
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

    /// Settled gain in dB at one frequency, measured through the chain with a
    /// Hann-windowed DFT of the second half.
    fn chain_gain_db(
        correction: &CorrectionBank,
        tone: &EqEngine,
        applied_db: f32,
        bypassed: bool,
        frequency_hz: f32,
    ) -> f32 {
        let sr = f64::from(correction.sample_rate());
        let f = f64::from(frequency_hz);
        let window = (0.3 * sr) as usize;
        let amp = 0.05_f64;
        let mut buffer = vec![0.0_f32; 2 * window * 2];
        for n in 0..2 * window {
            let value = (amp * (2.0 * PI * f * n as f64 / sr).sin()) as f32;
            buffer[2 * n] = value;
            buffer[2 * n + 1] = value;
        }
        let mut stage = CorrectionStage::with_bank(*correction);
        let mut engine = tone.clone();
        let mut ramp = HeadroomRamp::new(correction.sample_rate());
        ramp.snap(applied_db);
        process_chain(
            &mut stage,
            &mut engine,
            &mut ramp,
            applied_db,
            bypassed,
            &mut buffer,
        )
        .expect("process");
        let (mut re, mut im, mut wsum) = (0.0_f64, 0.0_f64, 0.0_f64);
        for k in 0..window {
            let n = window + k;
            let w = 0.5 - 0.5 * (2.0 * PI * k as f64 / window as f64).cos();
            let theta = 2.0 * PI * f * n as f64 / sr;
            let y = f64::from(buffer[2 * n]);
            re += w * y * theta.cos();
            im -= w * y * theta.sin();
            wsum += w;
        }
        let magnitude = (re * re + im * im).sqrt() * 2.0 / wsum;
        (20.0 * (magnitude / amp).log10()) as f32
    }

    struct StressCase {
        name: &'static str,
        correction_db: [f32; GRAPHIC_BAND_COUNT],
        tone_db: [f32; GRAPHIC_BAND_COUNT],
    }

    fn stress_cases() -> Vec<StressCase> {
        let target = nf_target::TargetParams {
            bass_db: nf_target::MAX_BASS_DB,
            tilt_db_at_20k: nf_target::MIN_TILT_DB,
            treble_db: 0.0,
        };
        let user_db = [-4.0, -2.0, 0.0, 0.0, 2.0, 4.0, 3.0, 0.0, -3.0, -6.0];
        let realistic_tone = core::array::from_fn(|index| {
            let target_db =
                nf_target::response_db(&target, f64::from(GRAPHIC_FREQUENCIES_HZ[index])) as f32;
            (target_db + user_db[index]).clamp(-MAX_GRAPHIC_GAIN_DB, MAX_GRAPHIC_GAIN_DB)
        });
        vec![
            StressCase {
                name: "max boost at every centre",
                correction_db: [CORRECTION_MAX_DB; GRAPHIC_BAND_COUNT],
                tone_db: [MAX_GRAPHIC_GAIN_DB; GRAPHIC_BAND_COUNT],
            },
            StressCase {
                name: "max cut at every centre",
                correction_db: [CORRECTION_MIN_DB; GRAPHIC_BAND_COUNT],
                tone_db: [-MAX_GRAPHIC_GAIN_DB; GRAPHIC_BAND_COUNT],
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
                tone_db: core::array::from_fn(|i| {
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
                tone_db: realistic_tone,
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
    fn branch_peak_hz(correction: &CorrectionBank, tone: &EqEngine, bypass: bool) -> f32 {
        let preamp_db = correction.preamp_db();
        composite_peak(correction.sample_rate(), |channel, frequency_hz| {
            let tone_db = tone.channel_response_db(channel, frequency_hz);
            if bypass {
                preamp_db + tone_db
            } else {
                preamp_db + correction.channel_filter_response_db(channel, frequency_hz) + tone_db
            }
        })
        .1
    }

    #[test]
    fn headroom_is_zero_for_a_flat_chain() {
        let correction = correction_bank(48_000, &[0.0; GRAPHIC_BAND_COUNT]);
        let tone = tone_engine(48_000, &[0.0; GRAPHIC_BAND_COUNT]);
        assert_eq!(chain_headroom(&correction, &tone), ChainHeadroom::default());
    }

    #[test]
    fn tone_boost_alone_is_covered_by_headroom() {
        // No correction at all: a +12 dB target and user boost must still be
        // cancelled by the whole-chain headroom.
        for sample_rate in SAMPLE_RATES {
            let correction = correction_bank(sample_rate, &[0.0; GRAPHIC_BAND_COUNT]);
            let tone = tone_engine(sample_rate, &[MAX_GRAPHIC_GAIN_DB; GRAPHIC_BAND_COUNT]);
            let head = chain_headroom(&correction, &tone);
            assert!(head.applied_db < -6.0, "{sample_rate} Hz: {head:?}");
            let peak_hz = branch_peak_hz(&correction, &tone, false);
            let mut worst = 0.0_f32;
            for frequency in sweep_frequencies(sample_rate, peak_hz) {
                let run = chain_sine(&correction, &tone, head.applied_db, false, frequency);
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
    fn auto_off_is_bit_identical_to_the_previous_chain() {
        // With a zero headroom target the output must equal the correction stage
        // followed by the engine, bit for bit: the off switch is exact.
        let gains = [4.0, 2.0, 0.0, 2.0, -0.5, -3.0, 1.0, -0.5, 0.5, 1.0];
        let correction = correction_bank(
            48_000,
            &[-4.0, -2.5, -1.0, 0.0, 1.5, 2.5, 1.0, -1.5, -3.0, -4.5],
        );
        let tone = tone_engine(48_000, &gains);
        let input: Vec<f32> = (0..2_000).map(|n| 0.5 * (n as f32 * 0.01).sin()).collect();

        let mut expected = input.clone();
        let mut stage = CorrectionStage::with_bank(correction);
        let mut engine = tone.clone();
        stage.process_interleaved(&mut expected, false).unwrap();
        engine.process_interleaved(&mut expected).unwrap();

        let mut actual = input.clone();
        let mut stage = CorrectionStage::with_bank(correction);
        let mut engine = tone;
        let mut ramp = HeadroomRamp::new(48_000);
        process_chain(&mut stage, &mut engine, &mut ramp, 0.0, false, &mut actual).unwrap();
        let bits = |v: &[f32]| v.iter().map(|x| x.to_bits()).collect::<Vec<_>>();
        assert_eq!(bits(&actual), bits(&expected));
    }

    #[test]
    fn headroom_gain_ramps_without_steps() {
        let mut ramp = HeadroomRamp::new(48_000);
        let mut buffer = vec![0.5_f32; 4_800 * 2];
        ramp.apply_interleaved(&mut buffer, 2, -6.0);
        let target = db_to_gain(-6.0);
        let mut previous = 0.5_f32;
        let mut largest_step = 0.0_f32;
        for frame in buffer.as_chunks::<2>().0 {
            largest_step = largest_step.max((frame[0] - previous).abs());
            previous = frame[0];
        }
        assert!(
            largest_step <= 0.5 / 480.0 + 1e-6,
            "stepped by {largest_step}"
        );
        assert!((ramp.current() - target).abs() < 1e-6);
    }

    /// Every stress case, rate and played branch: the settled output must stay
    /// at or below 0 dBFS with headroom on and the engine's hard clip must
    /// never engage. Run with `--release`; the debug sweep is too slow.
    #[test]
    #[cfg_attr(debug_assertions, ignore = "heavy sweep; run with --release")]
    fn stress_chain_headroom_keeps_every_branch_at_or_below_full_scale() {
        for case in stress_cases() {
            for sample_rate in SAMPLE_RATES {
                let correction = correction_bank(sample_rate, &case.correction_db);
                let tone = tone_engine(sample_rate, &case.tone_db);
                let head = chain_headroom(&correction, &tone);
                assert!(
                    head.applied_db > -48.0,
                    "{}: headroom hit the floor",
                    case.name
                );
                for (name, bypassed) in [("active", false), ("bypass", true)] {
                    let own = if bypassed {
                        head.bypass_db
                    } else {
                        head.active_db
                    };
                    let peak_hz = branch_peak_hz(&correction, &tone, bypassed);
                    let mut worst_settled = 0.0_f32;
                    let mut worst_block = 0.0_f32;
                    let mut clips = 0_u64;
                    let mut transients = 0_u64;
                    for frequency in sweep_frequencies(sample_rate, peak_hz) {
                        let run =
                            chain_sine(&correction, &tone, head.applied_db, bypassed, frequency);
                        worst_settled = worst_settled.max(run.settled_peak);
                        worst_block = worst_block.max(run.block_peak);
                        clips += run.settled_clips;
                        transients += run.transient_clips;
                    }
                    eprintln!(
                        "{:<60} {:>6} Hz  {:<6}  own {:>7.2} dB  applied {:>7.2} dB  settled {:>8.4} dBFS  block {:>8.4} dBFS  settled clips {}  start-up clips {}",
                        case.name, sample_rate, name, own, head.applied_db,
                        20.0 * worst_settled.log10(), 20.0 * worst_block.log10(), clips, transients
                    );
                    assert!(
                        worst_settled <= 1.0 + 1e-5,
                        "{}, {sample_rate} Hz, {name}: settled {} dBFS",
                        case.name,
                        20.0 * worst_settled.log10()
                    );
                    assert_eq!(
                        clips, 0,
                        "{}, {sample_rate} Hz, {name}: hard clip engaged",
                        case.name
                    );
                }
            }
        }
    }

    /// Hold-to-bypass must not change the level beyond what the correction does:
    /// with headroom on, the bypass-minus-active difference at each ISO centre
    /// must match the difference with headroom off, within 0.01 dB.
    #[test]
    fn headroom_keeps_the_bypass_level_difference_unchanged() {
        for case in stress_cases() {
            for sample_rate in SAMPLE_RATES {
                let correction = correction_bank(sample_rate, &case.correction_db);
                let tone = tone_engine(sample_rate, &case.tone_db);
                let applied = chain_headroom(&correction, &tone).applied_db;
                for frequency in GRAPHIC_FREQUENCIES_HZ {
                    let diff = |head: f32| {
                        chain_gain_db(&correction, &tone, head, true, frequency)
                            - chain_gain_db(&correction, &tone, head, false, frequency)
                    };
                    let (on, off) = (diff(applied), diff(0.0));
                    assert!(
                        (on - off).abs() < 0.01,
                        "{}, {sample_rate} Hz, {frequency} Hz: bypass-minus-active {on} dB with headroom, {off} dB without",
                        case.name
                    );
                }
            }
        }
    }
}
