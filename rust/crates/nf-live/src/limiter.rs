use super::{gain::approach, safety_clip, PROCESS_FADE_MS};

/// Default true-peak limiter ceiling in dBFS, matching the default
/// `safety.limiterCeilingDbfs` of a profile. Used when no profile is active or
/// a ceiling value is not finite.
pub const DEFAULT_LIMITER_CEILING_DBFS: f32 = -0.3;

/// Documented profile range for `safety.limiterCeilingDbfs`, in dBFS.
pub const MIN_LIMITER_CEILING_DBFS: f32 = -12.0;

pub const MAX_LIMITER_CEILING_DBFS: f32 = 0.0;

/// A short polyphase FIR can slightly under-read a true peak between
/// frequencies, so the target keeps a 0.002 linear guard below the ceiling
/// and the detection threshold keeps a 1.0002 linear guard above it.
pub(super) const LIMITER_TARGET_GUARD: f32 = 0.998;

pub(super) const LIMITER_DETECT_GUARD: f32 = 1.0002;

/// Clamp a limiter ceiling in dBFS to the profile's documented -12..0 range;
/// a non-finite value falls back to the default -0.3 dBFS.
pub fn sanitize_limiter_ceiling_dbfs(dbfs: f32) -> f32 {
    if !dbfs.is_finite() {
        DEFAULT_LIMITER_CEILING_DBFS
    } else {
        dbfs.clamp(MIN_LIMITER_CEILING_DBFS, MAX_LIMITER_CEILING_DBFS)
    }
}

/// Linear gain of a limiter ceiling in dBFS, after clamping and fallback.
pub fn limiter_ceiling_gain(dbfs: f32) -> f32 {
    10.0_f32.powf(sanitize_limiter_ceiling_dbfs(dbfs) / 20.0)
}

/// Lookahead from input to output. 1.5 ms gives the attack a smooth ramp over
/// the lookahead while staying short enough for live monitoring.
pub const LIMITER_LOOKAHEAD_MS: f32 = 1.5;

pub(super) const LIMITER_DETECT_HALF: usize = 6;

pub(super) const LIMITER_DETECT_TAPS: usize = LIMITER_DETECT_HALF * 2 + 1;

pub(super) const LIMITER_DETECT_PHASES: usize = 4;

pub(super) const LIMITER_DETECT_BETA: f64 = 8.0;

pub(super) const LIMITER_RING_LEN: usize = 1024;

pub(super) const LIMITER_RING_MASK: usize = LIMITER_RING_LEN - 1;

/// Stereo-linked true-peak limiter: 4x oversampled peak detection, a fixed
/// lookahead delay, a smooth attack that reaches the target by the scheduled
/// peak and a 100 ms release. Both channels share one gain. Its ceiling follows
/// the sound that plays: the active profile's limiter ceiling, or the default
/// of -0.3 dBTP for the original sound. Target and detection threshold are
/// derived from it. All state is fixed size, so
/// `process` never allocates, locks or logs.
pub struct TruePeakLimiter {
    pub(super) taps: [[f32; LIMITER_DETECT_TAPS]; LIMITER_DETECT_PHASES],
    pub(super) delay: [[f32; LIMITER_RING_LEN]; 2],
    pub(super) pos: usize,
    pub(super) lookahead: usize,
    pub(super) effective_lookahead: usize,
    pub(super) gain: f32,
    pub(super) release: f32,
    pub(super) frame: usize,
    /// Linear ceiling right now, the one it moves to, and the step per frame.
    pub(super) ceiling: f32,
    pub(super) next_ceiling: f32,
    pub(super) ceiling_step: f32,
    /// Share of a crossfade that one frame is.
    pub(super) fade_step: f32,
    /// Linear limiter target and detection threshold, derived from the ceiling.
    pub(super) target: f32,
    pub(super) detect_threshold: f32,
    /// Gain each output frame needs, indexed by frame modulo the ring. Only
    /// the frames from now to the end of the lookahead are read.
    pub(super) required: [f32; LIMITER_RING_LEN],
    /// `1 / (d + 1)`, so the attack ramp multiplies instead of dividing.
    pub(super) reciprocal: [f32; LIMITER_RING_LEN],
    /// Last frame with a requirement below unity; past it the scan is skipped.
    pub(super) limit_until: usize,
}

/// Lookahead samples for the limiter at `sample_rate`: the 1.5 ms target,
/// rounded to whole samples and clamped to the fixed delay line.
pub fn limiter_lookahead_samples(sample_rate: f64) -> usize {
    let rate = if sample_rate.is_finite() && sample_rate > 0.0 {
        sample_rate
    } else {
        48_000.0
    };
    let wanted = (rate * f64::from(LIMITER_LOOKAHEAD_MS) / 1_000.0).round() as usize;
    let max = LIMITER_RING_LEN - LIMITER_DETECT_TAPS - 2;
    wanted.clamp(LIMITER_DETECT_HALF + 1, max)
}

/// Total processing latency of the desktop live chain: the active correction
/// bank's latency (0 without speaker delay, 24 with it) plus the limiter
/// lookahead.
pub fn chain_latency_samples(sample_rate: f64, correction_latency_samples: usize) -> usize {
    correction_latency_samples + limiter_lookahead_samples(sample_rate)
}

impl TruePeakLimiter {
    /// Prepare the detector taps and lookahead for `sample_rate`. Runs on the
    /// control thread before the first callback, never in the callback.
    pub fn new(sample_rate: f64) -> Self {
        let mut limiter = Self {
            taps: [[0.0; LIMITER_DETECT_TAPS]; LIMITER_DETECT_PHASES],
            delay: [[0.0; LIMITER_RING_LEN]; 2],
            pos: 0,
            lookahead: 1,
            effective_lookahead: 1,
            gain: 1.0,
            release: 0.0,
            frame: 0,
            ceiling: 1.0,
            next_ceiling: 1.0,
            ceiling_step: 1.0,
            fade_step: 1.0,
            target: 1.0,
            detect_threshold: 1.0,
            required: [1.0; LIMITER_RING_LEN],
            reciprocal: core::array::from_fn(|d| 1.0 / (d + 1) as f32),
            limit_until: 0,
        };
        limiter.set_ceiling_dbfs(DEFAULT_LIMITER_CEILING_DBFS);
        limiter.prepare(sample_rate);
        limiter
    }

    /// Set the limiter ceiling in dBFS at once. The value is clamped to
    /// -12..0 dBFS and a non-finite value falls back to -0.3. Real-time safe:
    /// plain writes.
    pub fn set_ceiling_dbfs(&mut self, dbfs: f32) {
        self.next_ceiling = limiter_ceiling_gain(dbfs);
        self.move_ceiling(self.next_ceiling);
    }

    /// Move to another ceiling over the length of the crossfade between the
    /// sounds the two belong to, so the level never runs ahead of the fade.
    /// Real-time safe: plain writes.
    pub fn fade_ceiling_dbfs(&mut self, dbfs: f32) {
        let next = limiter_ceiling_gain(dbfs);
        if next != self.next_ceiling {
            self.next_ceiling = next;
            // At least one float step, so it always arrives.
            self.ceiling_step = ((next - self.ceiling).abs() * self.fade_step).max(f32::EPSILON);
        }
    }

    /// The target and the detection threshold follow the ceiling.
    fn move_ceiling(&mut self, ceiling: f32) {
        self.ceiling = ceiling;
        self.target = ceiling * LIMITER_TARGET_GUARD;
        self.detect_threshold = ceiling * LIMITER_DETECT_GUARD;
    }

    pub fn prepare(&mut self, sample_rate: f64) {
        let rate = if sample_rate.is_finite() && sample_rate > 0.0 {
            sample_rate
        } else {
            48_000.0
        };
        for (phase, taps) in self.taps.iter_mut().enumerate() {
            *taps = detector_taps(phase as f64 / LIMITER_DETECT_PHASES as f64);
        }
        self.lookahead = limiter_lookahead_samples(rate);
        self.effective_lookahead = self.lookahead - LIMITER_DETECT_HALF;
        self.fade_step = 1.0 / (rate as f32 * PROCESS_FADE_MS / 1_000.0).max(1.0);
        self.reset();
        self.release = if sample_rate.is_finite() && sample_rate > 0.0 {
            1.0 - (-1.0 / (0.1 * sample_rate as f32)).exp()
        } else {
            0.0
        };
    }

    /// Clear the delay line, gain and frame memory. Real-time safe.
    pub fn reset(&mut self) {
        self.delay = [[0.0; LIMITER_RING_LEN]; 2];
        self.pos = 0;
        self.gain = 1.0;
        self.frame = 0;
        self.required = [1.0; LIMITER_RING_LEN];
        self.limit_until = 0;
    }

    /// Total latency added by the lookahead line, in samples.
    pub fn lookahead_samples(&self) -> usize {
        self.lookahead
    }

    pub(super) fn detect_peak(&self, pos: usize) -> f32 {
        let mut peak = 0.0_f32;
        for phase in &self.taps {
            for channel in &self.delay {
                let mut sum = 0.0_f32;
                let mut index = pos;
                for tap in phase {
                    sum += *tap * channel[index];
                    index = (index + LIMITER_RING_LEN - 1) & LIMITER_RING_MASK;
                }
                if sum.is_finite() {
                    peak = peak.max(sum.abs());
                } else {
                    return f32::INFINITY;
                }
            }
        }
        peak
    }

    /// Process interleaved stereo samples in place. Real-time safe.
    pub fn process(&mut self, samples: &mut [f32]) {
        for frame in samples.as_chunks_mut::<2>().0 {
            if self.ceiling != self.next_ceiling {
                self.move_ceiling(approach(self.ceiling, self.next_ceiling, self.ceiling_step));
            }
            let pos = self.pos;
            let left = limiter_sanitize(frame[0]);
            let right = limiter_sanitize(frame[1]);
            self.delay[0][pos] = left;
            self.delay[1][pos] = right;

            let peak = self.detect_peak(pos);
            let required = if peak > self.detect_threshold {
                (self.target / peak).clamp(0.0, 1.0)
            } else {
                1.0
            };
            // The detected point lies between the output frames `scheduled - 1`
            // and `scheduled`, so both must be down to the required gain.
            let scheduled = self.frame + self.effective_lookahead;
            self.required[scheduled & LIMITER_RING_MASK] = required;
            let before = &mut self.required[(scheduled - 1) & LIMITER_RING_MASK];
            *before = before.min(required);
            if required < 1.0 {
                self.limit_until = scheduled;
            }

            // Every requirement ahead gets its own linear ramp that lands on
            // time; the lowest of those ramps wins. Following only the deepest
            // requirement would let an earlier, shallower peak through.
            let previous = self.gain;
            let mut next = previous;
            let mut floor = 1.0_f32;
            if self.frame <= self.limit_until {
                for d in 0..=self.effective_lookahead {
                    let wanted = self.required[(self.frame + d) & LIMITER_RING_MASK];
                    floor = floor.min(wanted);
                    if wanted < previous {
                        let ramp = if d == 0 {
                            wanted
                        } else {
                            previous - (previous - wanted) * self.reciprocal[d]
                        };
                        next = next.min(ramp);
                    }
                }
            }
            if next >= previous && floor > previous {
                // Release toward the lowest gain still needed ahead.
                let mut up = previous + (floor - previous) * self.release;
                if up == previous {
                    up = floor;
                }
                if floor >= 1.0 && up > 0.99999 {
                    up = 1.0;
                }
                next = up.min(floor);
            }
            self.gain = next;

            let read_pos = (pos + LIMITER_RING_LEN - self.lookahead) & LIMITER_RING_MASK;
            let out_left = self.delay[0][read_pos] * self.gain;
            let out_right = self.delay[1][read_pos] * self.gain;
            frame[0] = safety_clip(out_left);
            frame[1] = safety_clip(out_right);
            self.pos = (pos + 1) & LIMITER_RING_MASK;
            self.frame += 1;
        }
    }
}

pub(super) fn detector_taps(frac: f64) -> [f32; LIMITER_DETECT_TAPS] {
    let mut taps = [0.0_f32; LIMITER_DETECT_TAPS];
    if frac == 0.0 {
        taps[LIMITER_DETECT_HALF] = 1.0;
        return taps;
    }
    let normaliser = bessel_i0(LIMITER_DETECT_BETA);
    let mut sum = 0.0_f64;
    for (index, tap) in taps.iter_mut().enumerate() {
        let x = index as f64 - (LIMITER_DETECT_HALF as f64 + frac);
        let sinc = if x.abs() < 1.0e-12 {
            1.0
        } else if (x - x.round()).abs() < 1.0e-12 {
            0.0
        } else {
            (std::f64::consts::PI * x).sin() / (std::f64::consts::PI * x)
        };
        let distance = (index as f64 - LIMITER_DETECT_HALF as f64) / LIMITER_DETECT_HALF as f64;
        let window = if distance.abs() >= 1.0 {
            0.0
        } else {
            bessel_i0(LIMITER_DETECT_BETA * (1.0 - distance * distance).sqrt()) / normaliser
        };
        let value = sinc * window;
        *tap = value as f32;
        sum += value;
    }
    if sum.abs() > f64::EPSILON {
        for tap in &mut taps {
            *tap = (f64::from(*tap) / sum) as f32;
        }
    }
    taps
}

pub(super) fn bessel_i0(x: f64) -> f64 {
    let half = x / 2.0;
    let mut sum = 1.0_f64;
    let mut term = 1.0_f64;
    for order in 1..=64 {
        term *= (half / order as f64) * (half / order as f64);
        sum += term;
        if term < sum * 1.0e-16 {
            break;
        }
    }
    sum
}

#[inline]
pub(super) fn limiter_sanitize(value: f32) -> f32 {
    if value.is_finite() && !value.is_subnormal() {
        value
    } else {
        0.0
    }
}
