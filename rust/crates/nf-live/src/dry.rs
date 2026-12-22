//! The sound without Correction and EQ, and the crossfade to and from it.

use crate::gain::approach;
use crate::{Listening, PROCESS_FADE_MS};

/// Mixes the filtered sound with what replaces it: the input at the
/// correction preamp and channel timing for a bypass, or the untouched input
/// while Correction is off. Both mixes are linear ramps between signals that
/// are level-safe on their own, so a fade is never louder than its two ends.
#[derive(Default)]
pub(crate) struct Dry {
    /// The bypassed sound of the current block, written by the correction stage.
    bypass: Vec<f32>,
    /// Share of the filtered sound in the output, 0..=1.
    wet: f32,
    /// Share of the untouched input in the dry sound, 0..=1.
    off: f32,
    step: f32,
}

impl Dry {
    /// Run before the first callback (allocation is fine here).
    pub(crate) fn prepare(&mut self, sample_rate: f64, samples: usize) {
        self.bypass = vec![0.0; samples];
        self.step = 1.0 / (sample_rate as f32 * PROCESS_FADE_MS / 1_000.0).max(1.0);
    }

    /// Jump to `listening` without a fade. Used when the stream starts.
    pub(crate) fn snap(&mut self, listening: Listening) {
        (self.wet, self.off) = targets(listening);
    }

    pub(crate) fn buffer(&mut self, count: usize) -> &mut [f32] {
        &mut self.bypass[..count]
    }

    /// Replace the filtered `samples` by the sound `listening` asks for.
    /// Real-time safe.
    pub(crate) fn mix(&mut self, input: &[f32], samples: &mut [f32], listening: Listening) {
        let (wet, off) = targets(listening);
        if self.wet == 1.0 {
            // The dry sound is silent, so it can change at once.
            self.off = off;
            if wet == 1.0 {
                return;
            }
        }
        let bypass = self.bypass[..samples.len()].as_chunks::<2>().0;
        let input = input.as_chunks::<2>().0;
        for ((frame, bypass), input) in samples
            .as_chunks_mut::<2>()
            .0
            .iter_mut()
            .zip(bypass)
            .zip(input)
        {
            self.wet = approach(self.wet, wet, self.step);
            self.off = approach(self.off, off, self.step);
            for channel in 0..2 {
                // Full shares copy the sample, so an unfaded sound stays exact.
                let dry = if self.off == 1.0 {
                    input[channel]
                } else {
                    bypass[channel] + self.off * (input[channel] - bypass[channel])
                };
                frame[channel] = if self.wet == 0.0 {
                    dry
                } else {
                    dry + self.wet * (frame[channel] - dry)
                };
            }
        }
    }
}

/// The settled shares `(wet, off)` for a listening state. While the filtered
/// sound plays, the dry side waits at the bypassed sound.
fn targets(listening: Listening) -> (f32, f32) {
    match listening {
        Listening::On | Listening::Compare => (1.0, 0.0),
        Listening::Bypass => (0.0, 0.0),
        Listening::Off => (0.0, 1.0),
    }
}
