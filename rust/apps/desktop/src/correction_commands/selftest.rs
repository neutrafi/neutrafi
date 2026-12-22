//! The offline check of the bypass crossfade, for the diagnostics page.

use super::{CorrectionControl, CorrectionStage, CrossfadeSelfTest, CROSSFADE_TOLERANCE};

impl CorrectionControl {
    /// Offline self-test of the bypass crossfade on the live stage code.
    ///
    /// Runs a 1 kHz tone through a copy of the current bank: 100 ms wet, then
    /// 100 ms with bypass held. The bypass path must settle onto the
    /// level-matched, delay-aligned reference within the crossfade ramp.
    pub(crate) fn bypass_crossfade_selftest(&self) -> CrossfadeSelfTest {
        let sample_rate = self.sample_rate as usize;
        let phase = sample_rate / 10;
        let total = phase * 2;
        let amplitude = 0.1_f32;
        let omega = 2.0 * std::f32::consts::PI * 1_000.0 / self.sample_rate as f32;
        let mut interleaved = vec![0.0_f32; total * 2];
        for frame in 0..total {
            let value = amplitude * (omega * frame as f32).sin();
            interleaved[frame * 2] = value;
            interleaved[frame * 2 + 1] = value;
        }
        let input = interleaved.clone();

        let mut stage = CorrectionStage::with_bank(self.bank);
        let (wet, dry) = interleaved.split_at_mut(phase * 2);
        if stage.process_interleaved(wet, false).is_err()
            || stage.process_interleaved(dry, true).is_err()
        {
            return CrossfadeSelfTest {
                completed: false,
                settle_ms: f64::NAN,
                max_error: f64::NAN,
            };
        }

        // Expected bypass output: the input, delayed per channel, at the
        // designed preamp level. Delays are whole samples in this check.
        let preamp = self.bank.preamp_linear();
        let delays = self
            .delay_ms
            .map(|ms| ms * self.sample_rate as f32 / 1_000.0);
        let bank_latency = self.bank.latency_samples();
        let reference = |frame: usize, channel: usize| -> f32 {
            let delay = bank_latency + delays[channel].round() as usize;
            if frame < delay {
                0.0
            } else {
                input[(frame - delay) * 2 + channel] * preamp
            }
        };
        let mut last_bad: Option<usize> = None;
        let mut max_error = 0.0_f64;
        for frame in phase..total {
            for channel in 0..2 {
                let error =
                    f64::from((interleaved[frame * 2 + channel] - reference(frame, channel)).abs());
                max_error = max_error.max(error);
                if error > CROSSFADE_TOLERANCE {
                    last_bad = Some(frame);
                }
            }
        }
        let settle_frames = match last_bad {
            Some(frame) => frame - phase + 1,
            None => 0,
        };
        let settle_ms = settle_frames as f64 / sample_rate as f64 * 1_000.0;
        CrossfadeSelfTest {
            completed: settle_ms <= f64::from(nf_correction::BYPASS_CROSSFADE_MS) + 2.0
                && max_error.is_finite(),
            settle_ms,
            max_error,
        }
    }
}
