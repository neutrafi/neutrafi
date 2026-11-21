//! Allocation-free stereo correction stage with ramped bypass.

use crate::bank::{CorrectionBank, MAX_CORRECTION_STAGES};
use crate::settings::CorrectionError;

/// Bypass/enable ramp length. 10 ms is long enough to hide the step at low
/// frequencies and far shorter than a musical transient, so hold-to-bypass
/// still feels immediate.
pub const BYPASS_CROSSFADE_MS: f32 = 10.0;
const CHANNELS: usize = 2;
const DELAY_LEN: usize = 3842;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct BiquadState {
    z1: f64,
    z2: f64,
}

impl BiquadState {
    #[inline]
    fn process(&mut self, input: f32, coeffs: &nf_eq::BiquadCoeffs) -> f32 {
        let input = f64::from(input);
        let output = coeffs.b0 * input + self.z1;
        if !output.is_finite() {
            self.z1 = 0.0;
            self.z2 = 0.0;
            return 0.0;
        }
        self.z1 = flush_subnormal(coeffs.b1 * input - coeffs.a1 * output + self.z2);
        self.z2 = flush_subnormal(coeffs.b2 * input - coeffs.a2 * output);
        output as f32
    }
}

/// Stateful stereo Correction stage.
///
/// `process_interleaved` never allocates, locks, logs or computes coefficients.
/// The control thread publishes a new [`CorrectionBank`] and the audio thread
/// adopts it with a fixed-size copy.
#[derive(Clone, Debug)]
pub struct CorrectionStage {
    sample_rate: u32,
    bank: CorrectionBank,
    states: [[BiquadState; CHANNELS]; MAX_CORRECTION_STAGES],
    /// 1.0 = fully corrected, 0.0 = bypassed (preamp only).
    mix: f32,
    crossfade_step: f32,
    delay_buffer: Box<[[f32; DELAY_LEN]; CHANNELS]>,
    delay_pos: usize,
    delay_from: [f32; CHANNELS],
    delay_to: [f32; CHANNELS],
    delay_mix: f32,
    /// Smoothed whole-chain headroom gain (linear) of each branch: the
    /// corrected side and the bypassed side. They are applied before the
    /// bypass crossfade, so each gain fades together with its own branch.
    head_active: f32,
    head_bypass: f32,
}

/// Linear targets for the two branch headroom gains.
#[derive(Clone, Copy)]
struct HeadroomTargets {
    active: f32,
    bypass: f32,
}

impl CorrectionStage {
    /// Create a stage with a flat bank at `sample_rate`.
    pub fn new(sample_rate: u32) -> Self {
        let sample_rate = sample_rate.clamp(crate::MIN_SAMPLE_RATE, crate::MAX_SAMPLE_RATE);
        Self::with_bank(CorrectionBank::flat(sample_rate))
    }

    /// Create a stage around an already compiled bank. The stage starts fully
    /// wet, matching the bank's enabled state.
    pub fn with_bank(bank: CorrectionBank) -> Self {
        let sample_rate = bank
            .sample_rate()
            .clamp(crate::MIN_SAMPLE_RATE, crate::MAX_SAMPLE_RATE);
        Self {
            sample_rate,
            bank,
            states: [[BiquadState::default(); CHANNELS]; MAX_CORRECTION_STAGES],
            mix: if bank.enabled() { 1.0 } else { 0.0 },
            crossfade_step: crossfade_step(sample_rate),
            delay_buffer: Box::new([[0.0; DELAY_LEN]; CHANNELS]),
            delay_pos: 0,
            delay_from: bank.delay_samples(),
            delay_to: bank.delay_samples(),
            delay_mix: 1.0,
            head_active: 1.0,
            head_bypass: 1.0,
        }
    }

    /// Jump both branch headroom gains to `active_db` / `bypass_db` without
    /// ramping. Used when the stream starts.
    pub fn snap_headroom(&mut self, active_db: f32, bypass_db: f32) {
        self.head_active = db_to_gain(active_db);
        self.head_bypass = db_to_gain(bypass_db);
    }

    pub fn sample_rate(&self) -> u32 {
        self.sample_rate
    }

    pub fn bank(&self) -> &CorrectionBank {
        &self.bank
    }

    /// Adopt a newly published bank. Identical build ids are a no-op.
    ///
    /// Filter state is cleared because the coefficients changed; the stage
    /// does not crossfade between two different designs, only between the
    /// active and bypassed paths. Control-thread call sites should publish a
    /// complete new bank between audio callbacks.
    pub fn set_bank(&mut self, bank: CorrectionBank) {
        if bank.build_id() == self.bank.build_id() {
            return;
        }
        self.sample_rate = bank
            .sample_rate()
            .clamp(crate::MIN_SAMPLE_RATE, crate::MAX_SAMPLE_RATE);
        self.bank = bank;
        self.states = [[BiquadState::default(); CHANNELS]; MAX_CORRECTION_STAGES];
        self.crossfade_step = crossfade_step(self.sample_rate);
    }

    /// Adopt a bank only when its monotonic build id is newer.
    pub fn set_bank_if_newer(&mut self, bank: CorrectionBank) {
        if bank.build_id() != self.bank.build_id() {
            self.set_bank(bank);
        }
    }

    /// Clear recursive filter state without changing coefficients.
    pub fn reset(&mut self) {
        self.states = [[BiquadState::default(); CHANNELS]; MAX_CORRECTION_STAGES];
        self.mix = if self.bank.enabled() { 1.0 } else { 0.0 };
        self.delay_buffer.fill([0.0; DELAY_LEN]);
        self.delay_pos = 0;
        self.delay_from = self.bank.delay_samples();
        self.delay_to = self.bank.delay_samples();
        self.delay_mix = 1.0;
    }

    /// Process interleaved stereo f32 samples in place.
    ///
    /// `bypassed` is the live hold-to-bypass state. The stage's own `enabled`
    /// flag is combined with it; both produce the level-matched preamp-only
    /// path. The mix is ramped over [`BYPASS_CROSSFADE_MS`].
    pub fn process_interleaved(
        &mut self,
        samples: &mut [f32],
        bypassed: bool,
    ) -> Result<(), CorrectionError> {
        self.process_interleaved_with_headroom(samples, bypassed, 0.0, 0.0)
    }

    /// As [`process_interleaved`](Self::process_interleaved), with whole-chain
    /// automatic headroom per branch: `active_db` scales the corrected path and
    /// `bypass_db` the bypassed path (both <= 0). Each smoothed gain is applied
    /// before the crossfade, so the output is the convex mix of two branches
    /// that are each level-safe on their own and never exceeds either peak.
    /// With both at 0 dB the output is bit-identical to `process_interleaved`.
    pub fn process_interleaved_with_headroom(
        &mut self,
        samples: &mut [f32],
        bypassed: bool,
        active_db: f32,
        bypass_db: f32,
    ) -> Result<(), CorrectionError> {
        let targets = HeadroomTargets {
            active: db_to_gain(active_db),
            bypass: db_to_gain(bypass_db),
        };
        if !samples.len().is_multiple_of(CHANNELS) {
            return Err(CorrectionError::InvalidBufferLength {
                len: samples.len(),
                channels: CHANNELS,
            });
        }

        let active = self.is_active(bypassed);
        for frame in samples.as_chunks_mut::<CHANNELS>().0 {
            let output = self.process_frame([frame[0], frame[1]], active, targets);
            frame[0] = output[0];
            frame[1] = output[1];
        }
        Ok(())
    }

    /// Process split left/right stereo buffers in place.
    ///
    /// This is the same path as [`process_interleaved`], used by hosts that
    /// hand the plugin separate channel slices. Only the shorter of the two
    /// slices is processed. The call never allocates, locks or computes
    /// coefficients.
    pub fn process_stereo(&mut self, left: &mut [f32], right: &mut [f32], bypassed: bool) {
        let active = self.is_active(bypassed);
        let frames = left.len().min(right.len());
        let targets = HeadroomTargets {
            active: 1.0,
            bypass: 1.0,
        };
        for frame in 0..frames {
            let output = self.process_frame([left[frame], right[frame]], active, targets);
            left[frame] = output[0];
            right[frame] = output[1];
        }
    }

    #[inline]
    fn is_active(&self, bypassed: bool) -> bool {
        self.bank.enabled() && !bypassed
    }

    #[inline]
    fn process_frame(
        &mut self,
        input: [f32; CHANNELS],
        active: bool,
        targets: HeadroomTargets,
    ) -> [f32; CHANNELS] {
        // Alignment remains active in bypass so A/B compares EQ at matched timing.
        // Linear interpolation is bounded and stateless; unlike a Thiran allpass,
        // switching taps requires no additional recursive state (at the cost of HF loss).
        if self.delay_mix >= 1.0 && self.delay_to != self.bank.delay_samples() {
            self.delay_from = self.delay_to;
            self.delay_to = self.bank.delay_samples();
            self.delay_mix = 0.0;
        }
        let mut aligned = [0.0; CHANNELS];
        for (channel, sample) in aligned.iter_mut().enumerate() {
            self.delay_buffer[channel][self.delay_pos] = sanitize(input[channel]);
            let read = |delay: f32| {
                let whole = delay as usize;
                let frac = delay - whole as f32;
                let a = (self.delay_pos + DELAY_LEN - whole) % DELAY_LEN;
                let b = (a + DELAY_LEN - 1) % DELAY_LEN;
                self.delay_buffer[channel][a] * (1.0 - frac) + self.delay_buffer[channel][b] * frac
            };
            let old = read(self.delay_from[channel]);
            let new = read(self.delay_to[channel]);
            *sample = old + self.delay_mix * (new - old);
        }
        self.delay_pos = (self.delay_pos + 1) % DELAY_LEN;
        self.delay_mix = (self.delay_mix + self.crossfade_step).min(1.0);
        let input = aligned;
        let target = if active { 1.0 } else { 0.0 };
        if self.mix < target {
            self.mix = (self.mix + self.crossfade_step).min(target);
        } else if self.mix > target {
            self.mix = (self.mix - self.crossfade_step).max(target);
        }
        let mix = self.mix;
        self.head_active = approach(self.head_active, targets.active, self.crossfade_step);
        self.head_bypass = approach(self.head_bypass, targets.bypass, self.crossfade_step);
        let (head_active, head_bypass) = (self.head_active, self.head_bypass);
        let preamp = self.bank.preamp_linear();
        let stages = self.bank.stages();
        let states = &mut self.states;
        let mut output = [0.0_f32; CHANNELS];

        for (channel, slot) in output.iter_mut().enumerate() {
            let input = sanitize(input[channel]);
            let mut filtered = input;
            for (stage_index, stage) in stages.iter().enumerate() {
                if stage.channel.applies_to(channel) {
                    filtered = states[stage_index][channel].process(filtered, &stage.coeffs);
                }
            }
            let bypass_side = input * head_bypass;
            let mixed = bypass_side + mix * (filtered * head_active - bypass_side);
            *slot = finalize(mixed * preamp);
        }
        output
    }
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

fn crossfade_step(sample_rate: u32) -> f32 {
    let samples = (sample_rate as f32 * BYPASS_CROSSFADE_MS / 1_000.0).max(1.0);
    1.0 / samples
}

#[inline]
fn flush_subnormal(value: f64) -> f64 {
    if value.is_subnormal() {
        0.0
    } else {
        value
    }
}

#[inline]
fn sanitize(value: f32) -> f32 {
    if value.is_finite() && !value.is_subnormal() {
        value
    } else {
        0.0
    }
}

#[inline]
fn finalize(value: f32) -> f32 {
    if value.is_finite() {
        if value.is_subnormal() {
            0.0
        } else {
            value
        }
    } else {
        0.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::settings::{CorrectionSettings, CorrectionSource};
    use nf_eq::{Channel, FilterKind, ParametricBand};

    fn stage_with(gain_db: f32) -> CorrectionStage {
        let settings = CorrectionSettings {
            enabled: true,
            source: CorrectionSource::Room,
            bands: vec![ParametricBand {
                enabled: true,
                kind: FilterKind::Peaking,
                frequency_hz: 1_000.0,
                gain_db,
                q: 1.0,
                channel: Channel::Both,
            }],
            preamp_db: 0.0,
        };
        CorrectionStage::with_bank(CorrectionBank::from_settings(48_000, &settings).expect("bank"))
    }

    #[test]
    fn impulse_delay_and_fractional_interpolation() {
        let bank = CorrectionBank::flat(48_000)
            .with_channel_delay_ms([2.5 / 48.0, 0.0])
            .unwrap();
        let mut stage = CorrectionStage::with_bank(bank);
        let mut left = [1.0, 0.0, 0.0, 0.0, 0.0];
        let mut right = left;
        stage.process_stereo(&mut left, &mut right, true);
        assert_eq!(left, [0.0, 0.0, 0.5, 0.5, 0.0]);
        assert_eq!(right, [1.0, 0.0, 0.0, 0.0, 0.0]);
        let bank = CorrectionBank::flat(48_000)
            .with_channel_delay_ms([0.0, 3.0 / 48.0])
            .unwrap();
        let mut stage = CorrectionStage::with_bank(bank);
        let mut left = [1.0, 0.0, 0.0, 0.0, 0.0];
        let mut right = left;
        stage.process_stereo(&mut left, &mut right, false);
        assert_eq!(right, [0.0, 0.0, 0.0, 1.0, 0.0]);
    }

    #[test]
    fn maximum_delay_at_highest_rate_is_available() {
        let bank = CorrectionBank::flat(192_000)
            .with_channel_delay_ms([20.0, 0.0])
            .unwrap();
        let mut stage = CorrectionStage::with_bank(bank);
        let mut left = vec![0.0; 3842];
        let mut right = vec![0.0; 3842];
        left[0] = 1.0;
        stage.process_stereo(&mut left, &mut right, false);
        assert_eq!(left[3839], 0.0);
        assert_eq!(left[3840], 1.0);
        assert_eq!(left[3841], 0.0);
        assert!(CorrectionBank::flat(48_000)
            .with_channel_delay_ms([20.1, 0.0])
            .is_err());
        assert!(CorrectionBank::flat(48_000)
            .with_channel_delay_ms([1.0, 1.0])
            .is_err());
    }

    #[test]
    fn delay_change_crossfades() {
        let mut stage = CorrectionStage::new(48_000);
        let mut left = [0.0; 1024];
        let mut right = [0.0; 1024];
        for (i, sample) in left.iter_mut().enumerate() {
            *sample = (2.0 * std::f32::consts::PI * 997.0 * i as f32 / 48_000.0).sin();
        }
        stage.process_stereo(&mut left[..512], &mut right[..512], false);
        stage.set_bank(
            CorrectionBank::flat(48_000)
                .with_channel_delay_ms([100.0 / 48.0, 0.0])
                .unwrap(),
        );
        stage.process_stereo(&mut left[512..], &mut right[512..], false);
        assert!(left.windows(2).all(|pair| (pair[1] - pair[0]).abs() < 0.14));
    }

    #[test]
    fn rejects_non_stereo_buffers() {
        let mut stage = CorrectionStage::new(48_000);
        assert!(stage.process_interleaved(&mut [0.0; 3], false).is_err());
    }

    #[test]
    fn non_finite_input_becomes_silence() {
        let mut stage = stage_with(6.0);
        let mut samples = [f32::NAN, f32::INFINITY, f32::NEG_INFINITY, 0.25];
        stage
            .process_interleaved(&mut samples, false)
            .expect("process");
        assert!(samples.iter().all(|sample| sample.is_finite()));
        assert_eq!(samples[0], 0.0);
        assert_eq!(samples[1], 0.0);
        assert_eq!(samples[2], 0.0);
    }

    #[test]
    fn split_stereo_matches_interleaved_processing() {
        let settings = CorrectionSettings {
            enabled: true,
            source: CorrectionSource::Room,
            bands: vec![
                ParametricBand {
                    enabled: true,
                    kind: FilterKind::Peaking,
                    frequency_hz: 120.0,
                    gain_db: 4.0,
                    q: 1.0,
                    channel: Channel::Left,
                },
                ParametricBand {
                    enabled: true,
                    kind: FilterKind::Peaking,
                    frequency_hz: 2_400.0,
                    gain_db: -3.0,
                    q: 1.4,
                    channel: Channel::Right,
                },
            ],
            preamp_db: 0.0,
        };
        let mut interleaved_stage = CorrectionStage::with_bank(
            CorrectionBank::from_settings(48_000, &settings).expect("interleaved bank"),
        );
        let mut split_stage = CorrectionStage::with_bank(
            CorrectionBank::from_settings(48_000, &settings).expect("split bank"),
        );

        let frames = 512;
        let mut interleaved = vec![0.0_f32; frames * 2];
        for frame in 0..frames {
            let t = frame as f32 / 48_000.0;
            interleaved[frame * 2] = 0.2 * (2.0 * std::f32::consts::PI * 997.0 * t).sin();
            interleaved[frame * 2 + 1] = 0.15 * (2.0 * std::f32::consts::PI * 1_777.0 * t).sin();
        }
        let mut left = interleaved.iter().step_by(2).copied().collect::<Vec<_>>();
        let mut right = interleaved
            .iter()
            .skip(1)
            .step_by(2)
            .copied()
            .collect::<Vec<_>>();

        interleaved_stage
            .process_interleaved(&mut interleaved, false)
            .expect("interleaved");
        split_stage.process_stereo(&mut left, &mut right, false);

        for frame in 0..frames {
            assert_eq!(interleaved[frame * 2].to_bits(), left[frame].to_bits());
            assert_eq!(interleaved[frame * 2 + 1].to_bits(), right[frame].to_bits());
        }
    }

    #[test]
    fn oldest_bank_state_is_cleared_on_replacement() {
        let first = CorrectionBank::from_settings(
            48_000,
            &CorrectionSettings {
                enabled: true,
                source: CorrectionSource::Room,
                bands: vec![ParametricBand {
                    enabled: true,
                    kind: FilterKind::Peaking,
                    frequency_hz: 100.0,
                    gain_db: 6.0,
                    q: 1.0,
                    channel: Channel::Both,
                }],
                preamp_db: 0.0,
            },
        )
        .expect("bank");
        let second = CorrectionBank::from_settings(
            48_000,
            &CorrectionSettings {
                enabled: true,
                source: CorrectionSource::Room,
                bands: vec![ParametricBand {
                    enabled: true,
                    kind: FilterKind::Peaking,
                    frequency_hz: 200.0,
                    gain_db: 3.0,
                    q: 1.0,
                    channel: Channel::Both,
                }],
                preamp_db: 0.0,
            },
        )
        .expect("bank");
        let mut stage = CorrectionStage::with_bank(first);
        let mut samples = [0.5_f32; 32];
        stage
            .process_interleaved(&mut samples, false)
            .expect("first");
        stage.set_bank(second);
        assert_eq!(stage.bank().build_id(), second.build_id());
        assert!(stage
            .states
            .iter()
            .all(|pair| pair.iter().all(|state| *state == BiquadState::default())));
    }
}
