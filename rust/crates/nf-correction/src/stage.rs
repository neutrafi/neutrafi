//! Allocation-free stereo correction stage with ramped bypass.

use crate::bank::{CorrectionBank, FRACTIONAL_DELAY_TAPS, MAX_CORRECTION_STAGES};
use crate::settings::CorrectionError;

/// Bypass/enable ramp length. 10 ms is long enough to hide the step at low
/// frequencies and far shorter than a musical transient, so hold-to-bypass
/// still feels immediate.
pub const BYPASS_CROSSFADE_MS: f32 = 10.0;
const CHANNELS: usize = 2;
const DELAY_LEN: usize = (crate::MAX_SAMPLE_RATE as usize * 20 / 1_000) + FRACTIONAL_DELAY_TAPS + 1;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct BiquadState {
    z1: f64,
    z2: f64,
}

impl BiquadState {
    #[inline]
    fn process(&mut self, input: f64, coeffs: &nf_eq::BiquadCoeffs) -> f64 {
        let output = coeffs.b0 * input + self.z1;
        if !output.is_finite() {
            self.z1 = 0.0;
            self.z2 = 0.0;
            return 0.0;
        }
        self.z1 = flush_subnormal(coeffs.b1 * input - coeffs.a1 * output + self.z2);
        self.z2 = flush_subnormal(coeffs.b2 * input - coeffs.a2 * output);
        output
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
    /// Previously published bank and its filter memory. Both cascades run
    /// side by side during a short linear crossfade when the bank changes.
    old_bank: CorrectionBank,
    old_states: [[BiquadState; CHANNELS]; MAX_CORRECTION_STAGES],
    /// 0.0 = only old bank, 1.0 = only new bank (no fade active).
    bank_mix: f64,
    /// A third bank published during a fade runs after the current fade ends.
    pending_bank: Option<CorrectionBank>,
    /// Audio has run since construction or [`reset`](Self::reset). Before
    /// that, a new bank is adopted at once: there is no signal to fade from.
    running: bool,
    /// 1.0 = fully corrected, 0.0 = bypassed (preamp only).
    mix: f64,
    crossfade_step: f64,
    delay_buffer: Box<[[f32; DELAY_LEN]; CHANNELS]>,
    delay_pos: usize,
    delay_from: [f32; CHANNELS],
    delay_to: [f32; CHANNELS],
    delay_from_whole: [usize; CHANNELS],
    delay_to_whole: [usize; CHANNELS],
    delay_from_taps: [[f32; FRACTIONAL_DELAY_TAPS]; CHANNELS],
    delay_to_taps: [[f32; FRACTIONAL_DELAY_TAPS]; CHANNELS],
    delay_mix: f64,
    /// Smoothed whole-chain headroom gain (linear) of each branch: the
    /// corrected side and the bypassed side. They are applied before the
    /// bypass crossfade, so each gain fades together with its own branch.
    head_active: f64,
    head_bypass: f64,
}

/// Linear targets for the two branch headroom gains.
#[derive(Clone, Copy)]
struct HeadroomTargets {
    active: f64,
    bypass: f64,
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
            old_bank: bank,
            old_states: [[BiquadState::default(); CHANNELS]; MAX_CORRECTION_STAGES],
            bank_mix: 1.0,
            pending_bank: None,
            running: false,
            mix: if bank.enabled() { 1.0 } else { 0.0 },
            crossfade_step: crossfade_step(sample_rate),
            delay_buffer: Box::new([[0.0; DELAY_LEN]; CHANNELS]),
            delay_pos: 0,
            delay_from: bank.delay_samples(),
            delay_to: bank.delay_samples(),
            delay_from_whole: bank.delay_whole().map(|whole| whole as usize),
            delay_to_whole: bank.delay_whole().map(|whole| whole as usize),
            delay_from_taps: *bank.delay_taps(),
            delay_to_taps: *bank.delay_taps(),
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
    /// The previous cascade keeps its filter memory and runs beside the new
    /// one for a short linear crossfade, so a coefficient change never clears
    /// state under a running signal. A bank published while a fade is in
    /// progress waits for that fade to finish, then fades in itself.
    pub fn set_bank(&mut self, bank: CorrectionBank) {
        if bank.build_id() == self.bank.build_id() {
            return;
        }
        if let Some(pending) = self.pending_bank {
            if bank.build_id() == pending.build_id() {
                return;
            }
        }
        if self.bank_mix < 1.0 {
            self.pending_bank = Some(bank);
            return;
        }
        if !self.running {
            // Filter memory alone cannot tell: a flat bank has no stages and
            // so no state, yet its signal still needs a fade to a new design.
            self.adopt_bank_now(bank);
            return;
        }
        self.start_bank_fade(bank);
    }

    fn adopt_bank_now(&mut self, bank: CorrectionBank) {
        self.sample_rate = bank
            .sample_rate()
            .clamp(crate::MIN_SAMPLE_RATE, crate::MAX_SAMPLE_RATE);
        self.bank = bank;
        self.old_bank = bank;
        self.states = [[BiquadState::default(); CHANNELS]; MAX_CORRECTION_STAGES];
        self.old_states = [[BiquadState::default(); CHANNELS]; MAX_CORRECTION_STAGES];
        self.bank_mix = 1.0;
        self.pending_bank = None;
        self.crossfade_step = crossfade_step(self.sample_rate);
    }

    fn start_bank_fade(&mut self, bank: CorrectionBank) {
        self.sample_rate = bank
            .sample_rate()
            .clamp(crate::MIN_SAMPLE_RATE, crate::MAX_SAMPLE_RATE);
        self.old_bank = self.bank;
        self.old_states = self.states;
        self.bank = bank;
        self.states = [[BiquadState::default(); CHANNELS]; MAX_CORRECTION_STAGES];
        self.bank_mix = 0.0;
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
        self.old_states = [[BiquadState::default(); CHANNELS]; MAX_CORRECTION_STAGES];
        self.old_bank = self.bank;
        self.bank_mix = 1.0;
        self.pending_bank = None;
        self.running = false;
        self.mix = if self.bank.enabled() { 1.0 } else { 0.0 };
        self.delay_buffer.fill([0.0; DELAY_LEN]);
        self.delay_pos = 0;
        self.delay_from = self.bank.delay_samples();
        self.delay_to = self.bank.delay_samples();
        self.delay_from_whole = self.bank.delay_whole().map(|whole| whole as usize);
        self.delay_to_whole = self.bank.delay_whole().map(|whole| whole as usize);
        self.delay_from_taps = *self.bank.delay_taps();
        self.delay_to_taps = *self.bank.delay_taps();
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
        self.running = true;
        // Alignment remains active in bypass so A/B compares EQ at matched timing.
        // A Kaiser-windowed sinc gives an exact fractional delay in both
        // channels; both carry the same fixed bulk latency, so their relative
        // timing stays exact. Without a channel delay the taps are skipped and
        // the sample passes straight through. The previous delay keeps running
        // only during the short crossfade a delay change needs; switching
        // speaker delay on or off therefore changes the stage latency by the
        // bulk windowed-sinc latency, spread across that crossfade.
        if self.delay_mix >= 1.0 && self.delay_to != self.bank.delay_samples() {
            self.delay_from = self.delay_to;
            self.delay_from_whole = self.delay_to_whole;
            self.delay_from_taps = self.delay_to_taps;
            self.delay_to = self.bank.delay_samples();
            self.delay_to_whole = self.bank.delay_whole().map(|whole| whole as usize);
            self.delay_to_taps = *self.bank.delay_taps();
            self.delay_mix = 0.0;
        }
        // A delayed bank uses the taps on both channels, even when one
        // channel's own delay is zero, so both share the same bulk latency.
        let new_through_taps = self.delay_to != [0.0; 2];
        let old_through_taps = self.delay_from != [0.0; 2];
        let mut aligned = [0.0_f64; CHANNELS];
        for (channel, sample) in aligned.iter_mut().enumerate() {
            let sanitized = sanitize(input[channel]);
            // Keep the history filled even without a delay so a delay switched
            // on has real samples to read through the taps.
            self.delay_buffer[channel][self.delay_pos] = sanitized;
            let direct = f64::from(sanitized);
            let new = if new_through_taps {
                read_delay(
                    &self.delay_buffer[channel],
                    self.delay_pos,
                    self.delay_to_whole[channel],
                    &self.delay_to_taps[channel],
                )
            } else {
                direct
            };
            *sample = if self.delay_mix < 1.0 {
                let old = if old_through_taps {
                    read_delay(
                        &self.delay_buffer[channel],
                        self.delay_pos,
                        self.delay_from_whole[channel],
                        &self.delay_from_taps[channel],
                    )
                } else {
                    direct
                };
                old + self.delay_mix * (new - old)
            } else {
                new
            };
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
        let mut new_output = [0.0_f64; CHANNELS];
        let stages = self.bank.stages();
        let states = &mut self.states;
        let preamp = self.bank.preamp_gain();
        for (channel, slot) in new_output.iter_mut().enumerate() {
            let input = if input[channel].is_finite() {
                input[channel]
            } else {
                0.0
            };
            let mut filtered = input;
            for (stage_index, stage) in stages.iter().enumerate() {
                if stage.channel.applies_to(channel) {
                    filtered = states[stage_index][channel].process(filtered, &stage.coeffs);
                }
            }
            let bypass_side = input * head_bypass;
            let mixed = bypass_side + mix * (filtered * head_active - bypass_side);
            *slot = mixed * preamp;
        }
        if self.bank_mix < 1.0 {
            let mut old_output = [0.0_f64; CHANNELS];
            let old_stages = self.old_bank.stages();
            let old_states = &mut self.old_states;
            let old_preamp = self.old_bank.preamp_gain();
            for (channel, slot) in old_output.iter_mut().enumerate() {
                let input = if input[channel].is_finite() {
                    input[channel]
                } else {
                    0.0
                };
                let mut filtered = input;
                for (stage_index, stage) in old_stages.iter().enumerate() {
                    if stage.channel.applies_to(channel) {
                        filtered =
                            old_states[stage_index][channel].process(filtered, &stage.coeffs);
                    }
                }
                let bypass_side = input * head_bypass;
                let mixed = bypass_side + mix * (filtered * head_active - bypass_side);
                *slot = mixed * old_preamp;
            }
            let alpha = self.bank_mix;
            for channel in 0..CHANNELS {
                new_output[channel] =
                    old_output[channel] + alpha * (new_output[channel] - old_output[channel]);
            }
            self.bank_mix = (self.bank_mix + self.crossfade_step).min(1.0);
            if self.bank_mix >= 1.0 {
                self.bank_mix = 1.0;
                if let Some(pending) = self.pending_bank.take() {
                    self.start_bank_fade(pending);
                }
            }
        }
        [finalize(new_output[0]), finalize(new_output[1])]
    }
}

/// Read one channel through the windowed-sinc delay taps. `whole` integer
/// samples plus the fixed half-length centre and the stored fractional part.
#[inline]
fn read_delay(
    buffer: &[f32; DELAY_LEN],
    position: usize,
    whole: usize,
    taps: &[f32; FRACTIONAL_DELAY_TAPS],
) -> f64 {
    let mut index = (position + DELAY_LEN - whole % DELAY_LEN) % DELAY_LEN;
    let mut value = 0.0_f64;
    for tap in taps {
        value += f64::from(*tap) * f64::from(buffer[index]);
        index = if index == 0 { DELAY_LEN - 1 } else { index - 1 };
    }
    value
}

#[inline]
fn approach(current: f64, target: f64, step: f64) -> f64 {
    if current < target {
        (current + step).min(target)
    } else if current > target {
        (current - step).max(target)
    } else {
        current
    }
}

fn db_to_gain(db: f32) -> f64 {
    if db.is_finite() {
        10.0_f64.powf(f64::from(db) / 20.0)
    } else {
        1.0
    }
}

fn crossfade_step(sample_rate: u32) -> f64 {
    let samples = (sample_rate as f32 * BYPASS_CROSSFADE_MS / 1_000.0).max(1.0);
    1.0 / f64::from(samples)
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
fn finalize(value: f64) -> f32 {
    if value.is_finite() {
        let out = value as f32;
        if out.is_finite() && !out.is_subnormal() {
            out
        } else {
            0.0
        }
    } else {
        0.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bank::FRACTIONAL_DELAY_HALF;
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

    fn delay_stage(sample_rate: u32, delay_samples: f32) -> CorrectionStage {
        let bank = CorrectionBank::flat(sample_rate)
            .with_channel_delay_ms([delay_samples * 1_000.0 / sample_rate as f32, 0.0])
            .unwrap();
        CorrectionStage::with_bank(bank)
    }

    fn impulse_response(stage: &mut CorrectionStage, length: usize) -> Vec<f32> {
        let mut left = vec![0.0_f32; length];
        let mut right = vec![0.0_f32; length];
        left[0] = 1.0;
        stage.process_stereo(&mut left, &mut right, false);
        left
    }

    fn response_at(response: &[f32], frequency_hz: f64, sample_rate: f64) -> (f64, f64) {
        let w = 2.0 * std::f64::consts::PI * frequency_hz / sample_rate;
        let mut re = 0.0;
        let mut im = 0.0;
        for (index, value) in response.iter().enumerate() {
            let angle = w * index as f64;
            re += f64::from(*value) * angle.cos();
            im -= f64::from(*value) * angle.sin();
        }
        (re, im)
    }

    #[test]
    fn zero_delay_bank_passes_through_bit_identically_at_index_zero() {
        let bank = CorrectionBank::flat(48_000);
        assert_eq!(bank.latency_samples(), 0);
        let samples_left = [0.0, 1.0, -1.0, 0.123_456_79, -0.25, 1.0e-3, 0.75];
        let samples_right = [0.5, -0.5, 0.0, 0.333_333_34, -0.875, 1.0, -1.0];
        let mut left = samples_left;
        let mut right = samples_right;
        let mut stage = CorrectionStage::with_bank(bank);
        stage.process_stereo(&mut left, &mut right, false);
        for (actual, expected) in left.iter().zip(samples_left) {
            assert_eq!(actual.to_bits(), expected.to_bits());
        }
        for (actual, expected) in right.iter().zip(samples_right) {
            assert_eq!(actual.to_bits(), expected.to_bits());
        }

        let mut stage = CorrectionStage::with_bank(bank);
        let response = impulse_response(&mut stage, 16);
        assert_eq!(response[0], 1.0);
        assert!(response[1..].iter().all(|sample| *sample == 0.0));
    }

    #[test]
    fn impulse_delay_is_exact_and_windowed() {
        let mut stage = delay_stage(48_000, 2.5);
        let response = impulse_response(&mut stage, 128);
        // Fixed half-length bulk latency plus the requested 2.5 samples.
        let centre = FRACTIONAL_DELAY_HALF as f32 + 2.5;
        let peak = (0..response.len())
            .max_by(|a, b| response[*a].abs().total_cmp(&response[*b].abs()))
            .unwrap();
        assert!(
            (peak as f32 - centre).abs() <= 1.0,
            "impulse peak {peak}, expected near {centre}"
        );
        // Linear interpolation would leave only two non-zero taps; the sinc
        // tail carries the exact fractional delay.
        assert!(response.iter().filter(|value| value.abs() > 1.0e-4).count() > 8);
        let sum: f32 = response.iter().sum();
        assert!((sum - 1.0).abs() < 1.0e-3, "DC sum {sum}");
    }

    #[test]
    fn fractional_delay_has_flat_magnitude_to_20_khz() {
        let sample_rate = 44_100.0_f64;
        for fraction in [0.0_f32, 0.25, 0.5, 0.75] {
            let mut stage = delay_stage(44_100, fraction);
            let response = impulse_response(&mut stage, 256);
            for frequency in (0..=400).map(|step| step as f64 * 50.0) {
                let (re, im) = response_at(&response, frequency, sample_rate);
                let db = 20.0 * (re * re + im * im).sqrt().log10();
                assert!(
                    db.abs() < 0.05,
                    "fraction {fraction} at {frequency} Hz: {db} dB"
                );
            }
        }
    }

    #[test]
    fn fractional_delay_group_delay_is_exact_at_1_khz() {
        let sample_rate = 44_100.0_f64;
        let w = 2.0 * std::f64::consts::PI * 1_000.0 / sample_rate;
        for fraction in [0.0_f32, 0.25, 0.5, 0.75] {
            for whole in [0.0_f32, 3.0] {
                let requested = whole + fraction;
                let mut stage = delay_stage(44_100, requested);
                let response = impulse_response(&mut stage, 256);
                let (re, im) = response_at(&response, 1_000.0, sample_rate);
                let mut re_n = 0.0;
                let mut im_n = 0.0;
                for (index, value) in response.iter().enumerate() {
                    let angle = w * index as f64;
                    let value = f64::from(*value);
                    re_n += index as f64 * value * angle.cos();
                    im_n -= index as f64 * value * angle.sin();
                }
                let denominator = re * re + im * im;
                let measured = (re_n * re + im_n * im) / denominator;
                // Zero requested delay means a bank without speaker delay, so
                // it passes straight through with no bulk latency.
                let expected = if requested == 0.0 {
                    0.0
                } else {
                    FRACTIONAL_DELAY_HALF as f64 + f64::from(requested)
                };
                assert!(
                    (measured - expected).abs() <= 0.01,
                    "requested {requested}: group delay {measured}, expected {expected}"
                );
            }
        }
    }

    #[test]
    fn maximum_delay_at_highest_rate_is_available() {
        let bank = CorrectionBank::flat(192_000)
            .with_channel_delay_ms([20.0, 0.0])
            .unwrap();
        let latency = bank.latency_samples();
        let mut stage = CorrectionStage::with_bank(bank);
        let mut left = vec![0.0; 4_000];
        let mut right = vec![0.0; 4_000];
        left[0] = 1.0;
        stage.process_stereo(&mut left, &mut right, false);
        let expected = 3_840 + latency;
        assert!(left[expected] > 0.9999, "centre {}", left[expected]);
        assert!(left[expected - 1].abs() < 1.0e-6);
        assert!(left[expected + 1].abs() < 1.0e-6);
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
    fn removing_delay_crossfades_without_a_step_or_nan() {
        let delayed = CorrectionBank::flat(48_000)
            .with_channel_delay_ms([100.0 / 48.0, 0.0])
            .unwrap();
        let mut stage = CorrectionStage::with_bank(delayed);
        let mut left = [0.0; 1024];
        let mut right = [0.0; 1024];
        for (i, sample) in left.iter_mut().enumerate() {
            *sample = (2.0 * std::f32::consts::PI * 997.0 * i as f32 / 48_000.0).sin();
        }
        stage.process_stereo(&mut left[..512], &mut right[..512], false);
        stage.set_bank(CorrectionBank::flat(48_000));
        stage.process_stereo(&mut left[512..], &mut right[512..], false);
        assert!(left.iter().all(|sample| sample.is_finite()));
        assert!(right.iter().all(|sample| sample.is_finite()));
        assert!(left.windows(2).all(|pair| (pair[1] - pair[0]).abs() < 0.14));
        assert!(right
            .windows(2)
            .all(|pair| (pair[1] - pair[0]).abs() < 0.14));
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

    fn bank_with_bands(bands: &[(f32, f32, f32)]) -> CorrectionBank {
        let settings = CorrectionSettings {
            enabled: true,
            source: CorrectionSource::Room,
            bands: bands
                .iter()
                .map(|(frequency_hz, gain_db, q)| ParametricBand {
                    enabled: true,
                    kind: FilterKind::Peaking,
                    frequency_hz: *frequency_hz,
                    gain_db: *gain_db,
                    q: *q,
                    channel: Channel::Both,
                })
                .collect(),
            preamp_db: 0.0,
        };
        CorrectionBank::from_settings(48_000, &settings).expect("bank")
    }

    /// Largest sample-to-sample output change over a block of a running sine,
    /// phase continuous across calls.
    fn next_sine_block(stage: &mut CorrectionStage, frame: &mut usize) -> f32 {
        next_sine_frames(stage, frame, 1_024)
    }

    fn next_sine_frames(stage: &mut CorrectionStage, frame: &mut usize, frames: usize) -> f32 {
        let mut left = vec![0.0_f32; frames];
        let mut right = left.clone();
        for (index, sample) in left.iter_mut().enumerate() {
            let t = (*frame + index) as f32 / 48_000.0;
            *sample = 0.4 * (2.0 * std::f32::consts::PI * 997.0 * t).sin();
        }
        *frame += frames;
        stage.process_stereo(&mut left, &mut right, false);
        left.windows(2)
            .map(|pair| (pair[1] - pair[0]).abs())
            .fold(0.0, f32::max)
    }

    #[test]
    fn changing_banks_crossfades_without_a_step() {
        let first = bank_with_bands(&[(80.0, 6.0, 2.0), (4_000.0, -12.0, 3.0)]);
        let second = bank_with_bands(&[(80.0, -12.0, 1.0), (4_000.0, 6.0, 6.0)]);
        let mut stage = CorrectionStage::with_bank(first);
        let mut frame = 0;
        for _ in 0..8 {
            next_sine_block(&mut stage, &mut frame);
        }
        let before = next_sine_block(&mut stage, &mut frame);
        stage.set_bank(second);
        let mut transition = 0.0_f32;
        for _ in 0..4 {
            transition = transition.max(next_sine_block(&mut stage, &mut frame));
        }
        for _ in 0..8 {
            next_sine_block(&mut stage, &mut frame);
        }
        let after = next_sine_block(&mut stage, &mut frame);
        let normal = before.max(after);
        assert!(
            transition <= normal * 1.1 + 1.0e-5,
            "bank change stepped {transition}, normal step {normal}"
        );
    }

    #[test]
    fn a_bank_change_from_flat_fades_once_audio_runs() {
        let design = bank_with_bands(&[(997.0, -12.0, 1.0)]);
        let mut fresh = CorrectionStage::with_bank(CorrectionBank::flat(48_000));
        fresh.set_bank(design);
        assert_eq!(
            fresh.bank_mix, 1.0,
            "no audio yet, so the bank is adopted at once"
        );

        // A flat bank has no stages and so no filter state, but its signal
        // still has to fade into the new design.
        let mut stage = CorrectionStage::with_bank(CorrectionBank::flat(48_000));
        let mut frame = 0;
        next_sine_block(&mut stage, &mut frame);
        stage.set_bank(bank_with_bands(&[(997.0, -12.0, 1.0)]));
        assert_eq!(stage.bank_mix, 0.0);
    }

    #[test]
    fn a_third_bank_during_a_fade_waits_without_a_step() {
        let first = bank_with_bands(&[(80.0, 6.0, 2.0), (4_000.0, -12.0, 3.0)]);
        let second = bank_with_bands(&[(120.0, -12.0, 1.0), (2_000.0, 6.0, 6.0)]);
        let third = bank_with_bands(&[(60.0, -12.0, 4.0), (8_000.0, 6.0, 1.0)]);
        let second_id = second.build_id();
        let third_id = third.build_id();
        let mut stage = CorrectionStage::with_bank(first);
        let mut frame = 0;
        for _ in 0..8 {
            next_sine_block(&mut stage, &mut frame);
        }
        let before = next_sine_block(&mut stage, &mut frame);
        stage.set_bank(second);
        let mut transition = 0.0_f32;
        // Less than the 10 ms fade, then the third bank arrives.
        transition = transition.max(next_sine_frames(&mut stage, &mut frame, 200));
        stage.set_bank(third);
        assert_eq!(stage.bank().build_id(), second_id);
        assert_eq!(
            stage.pending_bank.map(|bank| bank.build_id()),
            Some(third_id)
        );
        for _ in 0..2 {
            transition = transition.max(next_sine_frames(&mut stage, &mut frame, 600));
        }
        assert_eq!(stage.bank().build_id(), third_id);
        for _ in 0..8 {
            next_sine_block(&mut stage, &mut frame);
        }
        let after = next_sine_block(&mut stage, &mut frame);
        let normal = before.max(after);
        assert!(
            transition <= normal * 1.1 + 1.0e-5,
            "third bank stepped {transition}, normal step {normal}"
        );
    }

    #[test]
    fn cascade_keeps_f64_precision_between_stages() {
        let bands: Vec<ParametricBand> = (0..16)
            .map(|index| ParametricBand {
                enabled: true,
                kind: FilterKind::Peaking,
                frequency_hz: 25.0 * 2.0_f32.powf(index as f32 * 0.55),
                gain_db: -3.0 - (index % 4) as f32,
                q: 3.0,
                channel: match index % 3 {
                    0 => Channel::Left,
                    1 => Channel::Right,
                    _ => Channel::Both,
                },
            })
            .collect();
        let settings = CorrectionSettings {
            enabled: true,
            source: CorrectionSource::Room,
            bands: bands.clone(),
            preamp_db: 0.0,
        };
        let bank = CorrectionBank::from_settings(48_000, &settings).expect("bank");
        let latency = bank.latency_samples();
        let mut stage = CorrectionStage::with_bank(bank);
        assert_eq!(stage.bank().preamp_db(), 0.0);

        let frames = 1_024;
        let mut interleaved = vec![0.0_f32; (frames + 2 * latency) * 2];
        let mut input = vec![0.0_f32; frames * 2];
        for frame in 0..frames {
            for channel in 0..2 {
                let value = 0.05
                    * ((frame as f32 * 0.013).sin()
                        + (frame as f32 * (0.3 + channel as f32)).sin());
                input[frame * 2 + channel] = value;
                interleaved[(frame + latency) * 2 + channel] = value;
            }
        }
        stage
            .process_interleaved(&mut interleaved, false)
            .expect("process");

        let stages: Vec<_> = bands
            .iter()
            .map(|band| {
                (
                    nf_eq::BiquadCoeffs::new(
                        band.kind,
                        48_000.0,
                        band.frequency_hz,
                        band.gain_db,
                        band.q,
                    ),
                    band.channel,
                )
            })
            .collect();
        let mut states = [
            vec![(0.0_f64, 0.0_f64); stages.len()],
            vec![(0.0_f64, 0.0_f64); stages.len()],
        ];
        for frame in 0..frames {
            for channel in 0..2 {
                let mut value = f64::from(input[frame * 2 + channel]);
                for (state, (coeffs, stage_channel)) in
                    states[channel].iter_mut().zip(stages.iter())
                {
                    if stage_channel.applies_to(channel) {
                        let output = coeffs.b0 * value + state.0;
                        state.0 = coeffs.b1 * value - coeffs.a1 * output + state.1;
                        state.1 = coeffs.b2 * value - coeffs.a2 * output;
                        value = output;
                    }
                }
                let expected = value as f32;
                let actual = interleaved[(frame + 2 * latency) * 2 + channel];
                assert_eq!(
                    actual.to_bits(),
                    expected.to_bits(),
                    "frame {frame} channel {channel}"
                );
            }
        }
    }

    #[test]
    fn subnormal_delay_input_becomes_silence() {
        let mut stage = CorrectionStage::with_bank(CorrectionBank::flat(48_000));
        let mut samples = [f32::MIN_POSITIVE / 2.0; 8];
        stage
            .process_interleaved(&mut samples, false)
            .expect("process");
        assert!(samples.iter().all(|sample| *sample == 0.0));
    }

    const ALLOC_RATE: u32 = 48_000;
    const ALLOC_FRAMES: usize = 512;

    fn alloc_signal_blocks(count: usize, burst_block: Option<usize>) -> Vec<Vec<f32>> {
        (0..count)
            .map(|block| {
                let mut samples = vec![0.0_f32; ALLOC_FRAMES * 2];
                for frame in 0..ALLOC_FRAMES {
                    let index = block * ALLOC_FRAMES + frame;
                    let t = index as f32 / ALLOC_RATE as f32;
                    let mut left = 0.98 * (2.0 * std::f32::consts::PI * 997.0 * t).sin();
                    let mut right = 0.95 * (2.0 * std::f32::consts::PI * 1499.0 * t + 0.5).sin();
                    if burst_block == Some(block) && (128..384).contains(&frame) {
                        left = if (frame / 8) % 2 == 0 { 2.0 } else { -2.0 };
                        right = -left;
                    }
                    samples[frame * 2] = left;
                    samples[frame * 2 + 1] = right;
                }
                samples
            })
            .collect()
    }

    fn split_alloc_blocks(blocks: &[Vec<f32>]) -> (Vec<Vec<f32>>, Vec<Vec<f32>>) {
        let mut left = Vec::with_capacity(blocks.len());
        let mut right = Vec::with_capacity(blocks.len());
        for block in blocks {
            left.push(block.iter().step_by(2).copied().collect());
            right.push(block.iter().skip(1).step_by(2).copied().collect());
        }
        (left, right)
    }

    #[test]
    fn steady_processing_paths_do_not_allocate_or_free() {
        use crate::test_alloc::assert_no_alloc;

        let bank = bank_with_bands(&[(80.0, 4.0, 2.0), (4_000.0, -6.0, 3.0)]);
        let mut interleaved_stage = CorrectionStage::with_bank(bank);
        let mut stereo_stage = CorrectionStage::with_bank(bank);
        let mut warm_interleaved = [0.0_f32; ALLOC_FRAMES * 2];
        let mut warm_left = [0.0_f32; ALLOC_FRAMES];
        let mut warm_right = [0.0_f32; ALLOC_FRAMES];
        for frame in 0..ALLOC_FRAMES {
            let value =
                0.4 * (2.0 * std::f32::consts::PI * 997.0 * frame as f32 / ALLOC_RATE as f32).sin();
            warm_interleaved[frame * 2] = value;
            warm_interleaved[frame * 2 + 1] = -value;
            warm_left[frame] = value;
            warm_right[frame] = -value;
        }
        for _ in 0..4 {
            interleaved_stage
                .process_interleaved_with_headroom(&mut warm_interleaved, false, -2.0, -1.0)
                .expect("warm interleaved");
            stereo_stage.process_stereo(&mut warm_left, &mut warm_right, false);
        }

        let mut blocks = alloc_signal_blocks(4, Some(1));
        let (mut left_blocks, mut right_blocks) = split_alloc_blocks(&blocks);
        assert_no_alloc(|| {
            for block in &mut blocks {
                interleaved_stage
                    .process_interleaved_with_headroom(block, false, -2.0, -1.0)
                    .expect("process interleaved");
            }
            for (left, right) in left_blocks.iter_mut().zip(right_blocks.iter_mut()) {
                stereo_stage.process_stereo(left, right, false);
            }
        });
    }

    #[test]
    fn bank_changes_do_not_allocate_or_free() {
        use crate::test_alloc::assert_no_alloc;

        let first = bank_with_bands(&[(80.0, 6.0, 2.0), (4_000.0, -12.0, 3.0)]);
        let second = bank_with_bands(&[(120.0, -12.0, 1.0), (2_000.0, 6.0, 6.0)]);
        let third = bank_with_bands(&[(60.0, -12.0, 4.0), (8_000.0, 6.0, 1.0)]);
        let second_id = second.build_id();
        let third_id = third.build_id();
        let mut stage = CorrectionStage::with_bank(first);
        let mut warm = alloc_signal_blocks(4, None);
        for block in &mut warm {
            stage
                .process_interleaved_with_headroom(block, false, 0.0, 0.0)
                .expect("warm");
        }
        let mut blocks = alloc_signal_blocks(6, Some(2));
        assert_no_alloc(|| {
            stage.set_bank(second);
            stage
                .process_interleaved_with_headroom(&mut blocks[0][..400], false, 0.0, 0.0)
                .expect("partial fade");
            stage.set_bank(third);
            assert_eq!(stage.bank().build_id(), second_id);
            assert_eq!(
                stage.pending_bank.map(|bank| bank.build_id()),
                Some(third_id)
            );
            for block in &mut blocks[1..] {
                stage
                    .process_interleaved_with_headroom(block, false, 0.0, 0.0)
                    .expect("process fade");
            }
        });
        assert_eq!(stage.bank().build_id(), third_id);
        assert_eq!(stage.bank_mix, 1.0);
        assert!(stage.pending_bank.is_none());
    }

    #[test]
    fn speaker_delay_changes_do_not_allocate_or_free() {
        use crate::test_alloc::assert_no_alloc;

        let flat = CorrectionBank::flat(ALLOC_RATE);
        let delayed = flat.with_channel_delay_ms([1.0, 0.0]).expect("delay");
        let mut stage = CorrectionStage::with_bank(flat);
        let mut warm = alloc_signal_blocks(4, None);
        for block in &mut warm {
            stage
                .process_interleaved_with_headroom(block, false, 0.0, 0.0)
                .expect("warm");
        }
        let mut delayed_blocks = alloc_signal_blocks(4, Some(1));
        assert_no_alloc(|| {
            stage.set_bank(delayed);
            for block in &mut delayed_blocks {
                stage
                    .process_interleaved_with_headroom(block, false, 0.0, 0.0)
                    .expect("delayed");
            }
        });
        assert_eq!(
            stage.bank().latency_samples(),
            crate::FRACTIONAL_DELAY_LATENCY_SAMPLES
        );

        let flat_blocks = alloc_signal_blocks(4, Some(2));
        let (mut left_blocks, mut right_blocks) = split_alloc_blocks(&flat_blocks);
        assert_no_alloc(|| {
            stage.set_bank(flat);
            for (left, right) in left_blocks.iter_mut().zip(right_blocks.iter_mut()) {
                stage.process_stereo(left, right, false);
            }
        });
        assert_eq!(stage.bank().latency_samples(), 0);
    }

    #[test]
    fn bypass_toggling_does_not_allocate_or_free() {
        use crate::test_alloc::assert_no_alloc;

        let bank = bank_with_bands(&[(80.0, 6.0, 2.0), (1_000.0, -3.0, 1.0)]);
        let mut stage = CorrectionStage::with_bank(bank);
        let mut warm = alloc_signal_blocks(2, None);
        for block in &mut warm {
            stage
                .process_interleaved_with_headroom(block, false, -1.5, -0.5)
                .expect("warm");
        }
        let mut blocks = alloc_signal_blocks(6, Some(2));
        assert_no_alloc(|| {
            for (index, block) in blocks.iter_mut().enumerate() {
                stage
                    .process_interleaved_with_headroom(block, index % 2 == 1, -1.5, -0.5)
                    .expect("bypass toggle");
            }
        });
    }
}
