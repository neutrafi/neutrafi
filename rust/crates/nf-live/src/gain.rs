use super::{Arc, AtomicBool, AtomicU32, CheckPacket, Consumer, EqEngine, Ordering};

/// Software volume gain: `gain = level^2`, a power taper (unity at 1.0, exact
/// silence at 0, -6 dB at 0.5). Its level is `0.0..=1.0`, so it only attenuates.
/// The gain follows the level through a one-pole smoother with a 10 ms time
/// constant, so a drag never zippers. Mute ramps to silence through the same
/// smoother, so it never clicks.
pub struct SoftwareVolume {
    pub(super) level: Arc<AtomicU32>,
    pub(super) muted: Arc<AtomicBool>,
    pub(super) hardware_volume: Arc<AtomicBool>,
    pub(super) hardware_mute: Arc<AtomicBool>,
    pub(super) gain: f32,
    pub(super) coeff: f32,
}

impl SoftwareVolume {
    const TAU_SECONDS: f32 = 0.010;
    /// Below this distance the gain snaps to its target, so unity is reached exactly.
    const SNAP: f32 = 1.0e-6;

    pub fn new(
        level: Arc<AtomicU32>,
        muted: Arc<AtomicBool>,
        hardware_volume: Arc<AtomicBool>,
        hardware_mute: Arc<AtomicBool>,
    ) -> Self {
        Self {
            level,
            muted,
            hardware_volume,
            hardware_mute,
            gain: 1.0,
            coeff: 1.0,
        }
    }

    /// Run before the first callback (no allocation). Snaps to the current level.
    pub fn prepare(&mut self, sample_rate: f64) {
        let rate = sample_rate as f32;
        self.coeff = 1.0 - (-1.0 / (Self::TAU_SECONDS * rate)).exp();
        self.gain = self.target();
    }

    /// Current level squared, clamped to `0..=1`. A non-finite level passes at
    /// unity. The device's own controls win: a saved software level or mute
    /// never scales an output that has its own.
    pub fn target(&self) -> f32 {
        if self.muted.load(Ordering::Relaxed) && !self.hardware_mute.load(Ordering::Relaxed) {
            return 0.0;
        }
        if self.hardware_volume.load(Ordering::Relaxed) {
            return 1.0;
        }
        let level = f32::from_bits(self.level.load(Ordering::Relaxed));
        let level = if level.is_finite() {
            level.clamp(0.0, 1.0)
        } else {
            1.0
        };
        level * level
    }

    /// Scale interleaved samples by the smoothed gain. Real-time safe.
    pub fn apply(&mut self, samples: &mut [f32]) {
        let target = self.target();
        for sample in samples.iter_mut() {
            let distance = target - self.gain;
            let next = self.gain + distance * self.coeff;
            // Near unity the step can round to nothing in f32; snap then too.
            self.gain = if distance.abs() < Self::SNAP || next == self.gain {
                target
            } else {
                next
            };
            *sample *= self.gain;
        }
    }
}

/// Temporary Check-tab stage: mix matrix (stereo width, mono, solo), an
/// optional device-emulation engine and a gain. The limiter after it bounds a boost.
///
/// Every change ramps over [`CheckStage::RAMP_MS`]: the matrix and gain glide
/// to their new values, and a new emulation fades the old filters out, swaps
/// the engine while it is silent in the mix, then fades the new one in. The
/// make-up gain of an emulation applies to its own share of the mix, so a fade
/// is never louder than its two ends. The swap moves pointers only; the retired
/// engine goes back through the triple buffer and is dropped on the control
/// thread. No allocation, lock or syscall.
pub struct CheckStage {
    pub(super) consumer: Consumer<CheckPacket>,
    pub(super) engine: Option<Box<EqEngine>>,
    pub(super) engine_seq: u64,
    pub(super) matrix: [f32; 4],
    /// Gain of the plain sound.
    pub(super) gain: f32,
    /// Gain of the emulated sound, with its make-up.
    pub(super) wet_gain: f32,
    /// Share of the emulated signal in the output, 0..=1.
    pub(super) wet: f32,
    pub(super) step: f32,
    pub(super) rate: u32,
}

impl CheckStage {
    pub const RAMP_MS: f32 = 15.0;

    /// The emulation filters at the session rate, while one is playing.
    pub fn engine(&self) -> Option<&EqEngine> {
        self.engine.as_deref()
    }

    /// Share of the emulated signal in the output, 0..=1.
    pub fn wet(&self) -> f32 {
        self.wet
    }

    pub fn new(consumer: Consumer<CheckPacket>) -> Self {
        Self {
            consumer,
            engine: None,
            engine_seq: 0,
            matrix: CheckPacket::IDENTITY,
            gain: 1.0,
            wet_gain: 1.0,
            wet: 0.0,
            step: 1.0,
            rate: 0,
        }
    }

    /// Run before the first callback (allocation is fine here). Adopts the
    /// current packet without ramping and rebuilds its engine if Core Audio
    /// settled on another rate than the control side built for.
    pub fn prepare(&mut self, rate: u32) {
        self.rate = rate;
        self.step = 1.0 / (Self::RAMP_MS / 1_000.0 * rate as f32);
        let packet = self.consumer.read();
        std::mem::swap(&mut packet.engine, &mut self.engine);
        self.engine_seq = packet.seq;
        self.matrix = packet.matrix;
        self.gain = packet.gain;
        self.wet_gain = packet.gain * packet.make_up;
        if let Some(engine) = self.engine.as_mut() {
            if engine.sample_rate() != rate as f32 {
                match engine.at_rate(rate) {
                    Ok(rebuilt) => **engine = rebuilt,
                    Err(_) => self.engine = None,
                }
            }
        }
        self.wet = if self.engine.is_some() { 1.0 } else { 0.0 };
    }

    /// Clear the emulation's filter memory, keeping its engine. Real-time safe.
    pub fn reset(&mut self) {
        if let Some(engine) = self.engine.as_deref_mut() {
            engine.reset_state();
        }
    }

    /// Process interleaved stereo in place. Real-time safe.
    pub fn process(&mut self, samples: &mut [f32]) {
        let packet = self.consumer.read();
        if packet.seq != self.engine_seq && self.wet == 0.0 {
            // An engine built for another rate (published in the instant
            // before the live rate was known) is never adopted; the next
            // publish carries one at the live rate.
            let fits = packet
                .engine
                .as_ref()
                .is_none_or(|engine| engine.sample_rate() == self.rate as f32);
            if fits {
                std::mem::swap(&mut packet.engine, &mut self.engine);
                self.engine_seq = packet.seq;
            }
        }
        let playing = packet.seq == self.engine_seq && self.engine.is_some();
        let wet_target = if playing { 1.0 } else { 0.0 };
        let (matrix, gain) = (packet.matrix, packet.gain);
        // The side that is silent takes its new gain at once, and the side
        // that fades out keeps the gain it has.
        if self.wet == 0.0 && playing {
            self.wet_gain = gain * packet.make_up;
        } else if self.wet == 1.0 {
            self.gain = gain;
        }
        let (dry_gain, wet_gain) = if playing {
            (self.gain, gain * packet.make_up)
        } else {
            (gain, self.wet_gain)
        };
        let idle = |m: [f32; 4], g: f32| m == CheckPacket::IDENTITY && g == 1.0;
        if wet_target == 0.0
            && self.wet == 0.0
            && idle(matrix, gain)
            && idle(self.matrix, self.gain)
        {
            return;
        }
        for frame in samples.as_chunks_mut::<2>().0 {
            self.wet = approach(self.wet, wet_target, self.step);
            for (current, target) in self.matrix.iter_mut().zip(matrix) {
                *current = approach(*current, target, self.step);
            }
            self.gain = approach(self.gain, dry_gain, self.step);
            self.wet_gain = approach(self.wet_gain, wet_gain, self.step);
            let m = self.matrix;
            let (left, right) = (frame[0], frame[1]);
            let mut emulated = [m[0] * left + m[1] * right, m[2] * left + m[3] * right];
            *frame = emulated.map(|sample| sample * self.gain);
            if let Some(engine) = self.engine.as_deref_mut() {
                let _ = engine.process_interleaved_unclipped(&mut emulated);
                for (out, wet) in frame.iter_mut().zip(emulated) {
                    *out += self.wet * (wet * self.wet_gain - *out);
                }
            }
        }
    }
}

/// Step `current` toward `target` by at most `step`, landing on it exactly.
pub(super) fn approach(current: f32, target: f32, step: f32) -> f32 {
    if current < target {
        (current + step).min(target)
    } else {
        (current - step).max(target)
    }
}

/// Last guard of the limiter: never pass a non-finite sample or anything
/// beyond full scale.
pub(super) fn safety_clip(sample: f32) -> f32 {
    if sample.is_finite() {
        sample.clamp(-1.0, 1.0)
    } else {
        0.0
    }
}
