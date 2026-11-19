//! Allocation-free stereo correction stage with ramped bypass.

use crate::bank::{CorrectionBank, MAX_CORRECTION_STAGES};
use crate::settings::CorrectionError;

/// Bypass/enable ramp length. 10 ms is long enough to hide the step at low
/// frequencies and far shorter than a musical transient, so hold-to-bypass
/// still feels immediate.
pub const BYPASS_CROSSFADE_MS: f32 = 10.0;
const CHANNELS: usize = 2;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct BiquadState {
    z1: f32,
    z2: f32,
}

impl BiquadState {
    #[inline]
    fn process(&mut self, input: f32, coeffs: &nf_eq::BiquadCoeffs) -> f32 {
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
    /// 1.0 = fully corrected, 0.0 = bypassed (preamp only).
    mix: f32,
    crossfade_step: f32,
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
        }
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
        if samples.len() % CHANNELS != 0 {
            return Err(CorrectionError::InvalidBufferLength {
                len: samples.len(),
                channels: CHANNELS,
            });
        }

        let active = self.bank.enabled() && !bypassed;
        let target = if active { 1.0 } else { 0.0 };
        let preamp = self.bank.preamp_linear();
        let step = self.crossfade_step;
        let stages = self.bank.stages();
        let states = &mut self.states;

        for frame in samples.chunks_exact_mut(CHANNELS) {
            if self.mix < target {
                self.mix = (self.mix + step).min(target);
            } else if self.mix > target {
                self.mix = (self.mix - step).max(target);
            }
            let mix = self.mix;

            for channel in 0..CHANNELS {
                let input = sanitize(frame[channel]);
                let mut filtered = input;
                for (stage_index, stage) in stages.iter().enumerate() {
                    if stage.channel.applies_to(channel) {
                        filtered = states[stage_index][channel].process(filtered, &stage.coeffs);
                    }
                }
                let mixed = input + mix * (filtered - input);
                frame[channel] = finalize(mixed * preamp);
            }
        }
        Ok(())
    }
}

fn crossfade_step(sample_rate: u32) -> f32 {
    let samples = (sample_rate as f32 * BYPASS_CROSSFADE_MS / 1_000.0).max(1.0);
    1.0 / samples
}

#[inline]
fn flush_subnormal(value: f32) -> f32 {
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
        flush_subnormal(value)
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
