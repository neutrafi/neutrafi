//! Monitor settings, biquad state and meter state.
#![allow(clippy::wildcard_imports)]

use super::*;

/// Response in dB of one branch on one channel at one frequency, with every
/// gain that branch plays except automatic headroom itself.
pub(super) fn branch_response_db(
    correction: &CorrectionCoreBank,
    eq: &EqBank,
    branch: Branch,
    channel: usize,
    frequency_hz: f32,
) -> f32 {
    let correction_preamp = correction.preamp_db();
    match branch {
        // Dry: the correction cascade and the correction graphic, no EQ.
        Branch::Dry => {
            correction_preamp
                + correction.channel_filter_response_db(channel, frequency_hz)
                + graphic_db(&eq.graphic_correction, eq.sample_rate as f32, frequency_hz)
        }
        // Active: the cascade, then the EQ chain with the summed graphic.
        Branch::Active => {
            correction_preamp
                + correction.channel_filter_response_db(channel, frequency_hz)
                + eq.channel_response_db(channel, frequency_hz, &eq.graphic_summed)
        }
        // Bypass: the correction stage plays its preamp only, then the EQ
        // chain without the correction graphic.
        Branch::Bypass => {
            correction_preamp + eq.channel_response_db(channel, frequency_hz, &eq.graphic_eq)
        }
    }
}

/// Peak of one branch's composite response, in dB and Hz, over both channels.
pub(super) fn branch_peak(
    correction: &CorrectionCoreBank,
    eq: &EqBank,
    branch: Branch,
) -> (f32, f32) {
    composite_peak(eq.sample_rate, |channel, frequency_hz| {
        branch_response_db(correction, eq, branch, channel, frequency_hz)
    })
}

/// L/R solo state.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum SoloMode {
    #[default]
    Off,
    Left,
    Right,
}

/// Host-facing processing values, read once per block.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MonitorSettings {
    pub correction_enabled: bool,
    pub bypass: bool,
    pub output_trim_db: f32,
    pub preamp_db: f32,
    /// 0.0 = dry, 1.0 = fully corrected.
    pub dry_wet: f32,
    pub mono: bool,
    pub solo: SoloMode,
}

impl Default for MonitorSettings {
    fn default() -> Self {
        Self {
            correction_enabled: true,
            bypass: false,
            output_trim_db: 0.0,
            preamp_db: 0.0,
            dry_wet: 1.0,
            mono: false,
            solo: SoloMode::Off,
        }
    }
}

#[derive(Clone, Copy, Debug, Default)]
pub(super) struct BiquadState {
    pub(super) z1: f64,
    pub(super) z2: f64,
}

impl BiquadState {
    #[inline]
    pub(super) fn process(&mut self, input: f64, coeffs: &BiquadCoeffs) -> f64 {
        let output = coeffs.b0 * input + self.z1;
        if !output.is_finite() {
            // A non-finite result can only come from an overflowing state;
            // clear it so following samples are not poisoned.
            self.z1 = 0.0;
            self.z2 = 0.0;
            return 0.0;
        }

        self.z1 = flush_subnormal(coeffs.b1 * input - coeffs.a1 * output + self.z2);
        self.z2 = flush_subnormal(coeffs.b2 * input - coeffs.a2 * output);
        output
    }
}

/// Lock-free output meter shared between the audio thread and the editor.
///
/// The audio thread only performs relaxed atomic stores once per block. The
/// editor reads the latest block peaks and applies its own visual decay; no
/// lock, allocation or wake-up is involved on the audio thread.
#[derive(Debug)]
pub struct MeterState {
    pub(super) peak_l_bits: AtomicU32,
    pub(super) peak_r_bits: AtomicU32,
    pub(super) clipped: AtomicBool,
}

impl Default for MeterState {
    fn default() -> Self {
        Self::new()
    }
}

impl MeterState {
    pub fn new() -> Self {
        Self {
            peak_l_bits: AtomicU32::new(0),
            peak_r_bits: AtomicU32::new(0),
            clipped: AtomicBool::new(false),
        }
    }

    /// Record the absolute peaks of one block. Values above 0 dBFS latch the
    /// clip indicator until the editor clears it.
    pub fn record(&self, peak_l: f32, peak_r: f32) {
        let peak_l = if peak_l.is_finite() { peak_l } else { 0.0 };
        let peak_r = if peak_r.is_finite() { peak_r } else { 0.0 };
        self.peak_l_bits.store(peak_l.to_bits(), Ordering::Relaxed);
        self.peak_r_bits.store(peak_r.to_bits(), Ordering::Relaxed);
        if peak_l > 1.0 || peak_r > 1.0 {
            self.clipped.store(true, Ordering::Relaxed);
        }
    }

    /// Zero both peak values without clearing a latched clip.
    pub fn record_silence(&self) {
        self.record(0.0, 0.0);
    }

    /// Latest absolute peaks as linear gain.
    pub fn peaks(&self) -> (f32, f32) {
        (
            f32::from_bits(self.peak_l_bits.load(Ordering::Relaxed)),
            f32::from_bits(self.peak_r_bits.load(Ordering::Relaxed)),
        )
    }

    /// Whether a clip has been latched since the last [`clear_clip`].
    pub fn is_clipped(&self) -> bool {
        self.clipped.load(Ordering::Relaxed)
    }

    /// Clear the latched clip indicator.
    pub fn clear_clip(&self) {
        self.clipped.store(false, Ordering::Relaxed);
    }
}

#[cfg(test)]
mod tests;
