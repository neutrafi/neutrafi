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
    /// state under a running signal. A new filter that barely differs from an
    /// old one starts from its memory, so the bass does not dip while a narrow
    /// low filter builds up again. A bank published while a fade is in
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
        for (state, stage) in self.states.iter_mut().zip(self.bank.stages()) {
            let candidates = self
                .old_bank
                .stages()
                .iter()
                .enumerate()
                .filter(|(_, old)| old.channel == stage.channel)
                .map(|(index, old)| (index, &old.coeffs));
            if let Some(index) = stage.coeffs.closest_memory(candidates) {
                *state = self.old_states[index];
            }
        }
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

    /// As [`process_interleaved_with_headroom`](Self::process_interleaved_with_headroom),
    /// and write the sound without any filter to `dry`: the input after the
    /// channel delay, at the correction preamp and nothing else. The caller
    /// crossfades to it when a bypass takes out more than this stage. Both
    /// slices must have the same length.
    pub fn process_interleaved_with_dry(
        &mut self,
        samples: &mut [f32],
        dry: &mut [f32],
        bypassed: bool,
        active_db: f32,
        bypass_db: f32,
    ) -> Result<(), CorrectionError> {
        if !samples.len().is_multiple_of(CHANNELS) || dry.len() != samples.len() {
            return Err(CorrectionError::InvalidBufferLength {
                len: dry.len(),
                channels: CHANNELS,
            });
        }
        let targets = HeadroomTargets {
            active: db_to_gain(active_db),
            bypass: db_to_gain(bypass_db),
        };
        let active = self.is_active(bypassed);
        let frames = samples.as_chunks_mut::<CHANNELS>().0;
        for (frame, dry) in frames.iter_mut().zip(dry.as_chunks_mut::<CHANNELS>().0) {
            (*frame, *dry) = self.process_frame(*frame, active, targets);
        }
        Ok(())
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
            (*frame, _) = self.process_frame(*frame, active, targets);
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
            let (output, _) = self.process_frame([left[frame], right[frame]], active, targets);
            left[frame] = output[0];
            right[frame] = output[1];
        }
    }

    #[inline]
    fn is_active(&self, bypassed: bool) -> bool {
        self.bank.enabled() && !bypassed
    }

    /// One frame through the stage: the stage output, and the input after the
    /// channel delay at the preamp only.
    #[inline]
    fn process_frame(
        &mut self,
        input: [f32; CHANNELS],
        active: bool,
        targets: HeadroomTargets,
    ) -> ([f32; CHANNELS], [f32; CHANNELS]) {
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
        let mut dry = input.map(|sample| if sample.is_finite() { sample } else { 0.0 });
        let mut dry_gain = preamp;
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
            dry_gain = old_preamp + alpha * (preamp - old_preamp);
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
        for sample in &mut dry {
            *sample *= dry_gain;
        }
        (new_output.map(finalize), dry.map(finalize))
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
mod tests;

#[cfg(test)]
mod alloc_tests;
