//! The level controls after the EQ, ramped so that moving one never steps.

use super::*;

/// Strength, headroom, output trim, mono and solo as six gains that move
/// together: the dry and the wet share, then a 2x2 matrix from the mixed
/// channels to the outputs.
#[derive(Clone, Copy, Debug, Default)]
pub(super) struct Levels {
    now: [f64; 6],
    target: [f64; 6],
    step: [f64; 6],
    frames_left: u32,
}

impl Levels {
    /// Move to `settings` over `frames`, or at once when no audio has played.
    pub(super) fn set(&mut self, settings: &MonitorSettings, frames: u32, running: bool) {
        let wet = if settings.dry_wet.is_finite() {
            f64::from(settings.dry_wet.clamp(0.0, 1.0))
        } else {
            0.0
        };
        let gain = db_to_gain(settings.preamp_db) * db_to_gain(settings.output_trim_db);
        let share = if settings.mono { 0.5 } else { 0.0 };
        let left = f64::from(settings.solo != SoloMode::Right);
        let right = f64::from(settings.solo != SoloMode::Left);
        let target = [
            gain * (1.0 - wet),
            gain * wet,
            left * (1.0 - share),
            left * share,
            right * share,
            right * (1.0 - share),
        ];
        if !running {
            self.now = target;
            self.target = target;
            self.frames_left = 0;
        } else if target != self.target {
            self.target = target;
            self.step = core::array::from_fn(|i| (target[i] - self.now[i]) / f64::from(frames));
            self.frames_left = frames;
        }
    }

    /// Mix one frame of the dry and wet branches down to the two outputs.
    #[inline]
    pub(super) fn mix(&mut self, dry: [f64; 2], wet: [f64; 2]) -> [f64; 2] {
        if self.frames_left > 0 {
            self.frames_left -= 1;
            if self.frames_left == 0 {
                self.now = self.target;
            } else {
                for (now, step) in self.now.iter_mut().zip(self.step) {
                    *now += step;
                }
            }
        }
        let [dry_gain, wet_gain, ll, lr, rl, rr] = self.now;
        // The two shares sum to one gain and each branch is level-safe, so the
        // blend is too: |a*x + b*y| <= a|x| + b|y|.
        let left = dry[0] * dry_gain + wet[0] * wet_gain;
        let right = dry[1] * dry_gain + wet[1] * wet_gain;
        [left * ll + right * lr, left * rl + right * rr]
    }
}
