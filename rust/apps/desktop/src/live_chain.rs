//! Platform-neutral live audio chain:
//! Correction -> headroom -> tone -> Check -> safety clip -> software volume.
//!
//! The macOS `StereoProcessor` is a thin wrapper around [`LiveChain`], which
//! keeps the real-time logic testable without Core Audio.
//!
//! Tone hand-off: the control thread builds a complete `EqEngine` at the
//! session rate together with the headroom computed for it and publishes both
//! as one [`TonePacket`] through a lock-free triple buffer. At the top of each
//! block the audio thread adopts a new packet by swapping engine contents with
//! the packet's slot (pointer moves, no allocation, no lock) and takes the
//! headroom targets of both branches (active and bypass) from the same packet,
//! so tone and headroom change in the same block. Each branch gain is applied
//! inside the correction stage before its bypass crossfade, so it fades with
//! its branch. The swapped-out engine stays in the slot and is dropped by the
//! control thread when it next writes; the audio thread never frees memory.
//!
//! Clicks: when the new engine has the same stage layout as the old one the
//! filter memory is carried over (`EqEngine::adopt_state_from`), so tweaking a
//! band is click free. A layout change (band added/removed/disabled, channel
//! change) runs the old and new engines side by side through a 10 ms linear
//! crossfade, keeping the old engine's filter memory alive until the fade ends.
//!
//! Check: the temporary Check-tab override ([`CheckStage`]) runs after the
//! tone and before the limiter, so the limiter still bounds any boost it
//! makes. While no override is active it is skipped entirely.
//!
//! Clip metering: a block whose pre-limiter signal reaches full scale while the
//! chain input stays at or below full scale bumps a shared counter (one
//! relaxed atomic add). App boosts above input full scale do not count. The tray
//! polls it and latches the Clip state on the control side.

use crate::check_commands::CheckPacket;
use crate::correction_commands::{CorrectionRuntime, TonePacket};
use nf_correction::{ChainHeadroom, Consumer, CorrectionBank, CorrectionStage};
use nf_eq::EqEngine;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::Arc;

/// Software volume gain: `gain = level^2`, a power taper (unity at 1.0, exact
/// silence at 0, -6 dB at 0.5). Its level is `0.0..=1.0`, so it only attenuates.
/// The gain follows the level through a one-pole smoother with a 10 ms time
/// constant, so a drag never zippers. Mute ramps to silence through the same
/// smoother, so it never clicks.
pub struct SoftwareVolume {
    level: Arc<AtomicU32>,
    muted: Arc<AtomicBool>,
    hardware_volume: Arc<AtomicBool>,
    hardware_mute: Arc<AtomicBool>,
    gain: f32,
    coeff: f32,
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
    fn target(&self) -> f32 {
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
/// optional device-emulation engine and a gain, then the safety clip.
///
/// Every change ramps over [`CheckStage::RAMP_MS`]: the matrix and gain glide
/// to their new values, and a new emulation fades the old filters out, swaps
/// the engine while it is silent in the mix, then fades the new one in. The
/// swap moves pointers only; the retired engine goes back through the triple
/// buffer and is dropped on the control thread. No allocation, lock or syscall.
pub struct CheckStage {
    consumer: Consumer<CheckPacket>,
    engine: Option<Box<EqEngine>>,
    engine_seq: u64,
    matrix: [f32; 4],
    gain: f32,
    /// Share of the emulated signal in the output, 0..=1.
    wet: f32,
    step: f32,
    rate: u32,
}

impl CheckStage {
    pub const RAMP_MS: f32 = 15.0;

    pub fn new(consumer: Consumer<CheckPacket>) -> Self {
        Self {
            consumer,
            engine: None,
            engine_seq: 0,
            matrix: CheckPacket::IDENTITY,
            gain: 1.0,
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
        if let Some(engine) = self.engine.as_mut() {
            if engine.sample_rate() != rate as f32 {
                match EqEngine::new(rate, 2, engine.settings().clone()) {
                    Ok(rebuilt) => **engine = rebuilt,
                    Err(_) => self.engine = None,
                }
            }
        }
        self.wet = if self.engine.is_some() { 1.0 } else { 0.0 };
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
        let wet_target = if packet.seq == self.engine_seq && self.engine.is_some() {
            1.0
        } else {
            0.0
        };
        let (matrix, gain) = (packet.matrix, packet.gain);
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
            self.gain = approach(self.gain, gain, self.step);
            let m = self.matrix;
            let (left, right) = (frame[0], frame[1]);
            let mut out = [m[0] * left + m[1] * right, m[2] * left + m[3] * right];
            if let Some(engine) = self.engine.as_deref_mut() {
                let mut emulated = out;
                let _ = engine.process_interleaved(&mut emulated);
                for (dry, wet) in out.iter_mut().zip(emulated) {
                    *dry += self.wet * (wet - *dry);
                }
            }
            frame[0] = safety_clip(out[0] * self.gain);
            frame[1] = safety_clip(out[1] * self.gain);
        }
    }
}

/// Step `current` toward `target` by at most `step`, landing on it exactly.
fn approach(current: f32, target: f32, step: f32) -> f32 {
    if current < target {
        (current + step).min(target)
    } else {
        (current - step).max(target)
    }
}

/// The safety stage after Check: never pass a non-finite sample or anything
/// beyond full scale.
fn safety_clip(sample: f32) -> f32 {
    if sample.is_finite() {
        sample.clamp(-1.0, 1.0)
    } else {
        0.0
    }
}

/// Default true-peak limiter ceiling in dBFS, matching the default
/// `safety.limiterCeilingDbfs` of a profile. Used when no profile is active or
/// a ceiling value is not finite.
pub const DEFAULT_LIMITER_CEILING_DBFS: f32 = -0.3;
/// Documented profile range for `safety.limiterCeilingDbfs`, in dBFS.
const MIN_LIMITER_CEILING_DBFS: f32 = -12.0;
const MAX_LIMITER_CEILING_DBFS: f32 = 0.0;
/// A short polyphase FIR can slightly under-read a true peak between
/// frequencies, so the target keeps a 0.002 linear guard below the ceiling
/// and the detection threshold keeps a 1.0002 linear guard above it.
const LIMITER_TARGET_GUARD: f32 = 0.998;
const LIMITER_DETECT_GUARD: f32 = 1.0002;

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
const LIMITER_DETECT_HALF: usize = 6;
const LIMITER_DETECT_TAPS: usize = LIMITER_DETECT_HALF * 2 + 1;
const LIMITER_DETECT_PHASES: usize = 4;
const LIMITER_DETECT_BETA: f64 = 8.0;
const LIMITER_RING_LEN: usize = 1024;
const LIMITER_RING_MASK: usize = LIMITER_RING_LEN - 1;

/// Stereo-linked true-peak limiter: 4x oversampled peak detection, a fixed
/// lookahead delay, a smooth attack that reaches the target by the scheduled
/// peak and a 100 ms release. Both channels share one gain. Its ceiling follows
/// the active profile's limiter ceiling (default -0.3 dBTP); target and
/// detection threshold are derived from it. All state is fixed size, so
/// `process` never allocates, locks or logs.
pub struct TruePeakLimiter {
    taps: [[f32; LIMITER_DETECT_TAPS]; LIMITER_DETECT_PHASES],
    delay: [[f32; LIMITER_RING_LEN]; 2],
    pos: usize,
    lookahead: usize,
    effective_lookahead: usize,
    gain: f32,
    release: f32,
    frame: usize,
    /// Linear limiter target and detection threshold, derived from the ceiling.
    target: f32,
    detect_threshold: f32,
    /// Gain each output frame needs, indexed by frame modulo the ring. Only
    /// the frames from now to the end of the lookahead are read.
    required: [f32; LIMITER_RING_LEN],
    /// `1 / (d + 1)`, so the attack ramp multiplies instead of dividing.
    reciprocal: [f32; LIMITER_RING_LEN],
    /// Last frame with a requirement below unity; past it the scan is skipped.
    limit_until: usize,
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

    /// Set the limiter ceiling in dBFS from the active profile. The value is
    /// clamped to -12..0 dBFS and a non-finite value falls back to -0.3; the
    /// target and detection threshold follow it. Real-time safe: plain writes.
    pub fn set_ceiling_dbfs(&mut self, dbfs: f32) {
        let ceiling = limiter_ceiling_gain(dbfs);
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
        self.delay = [[0.0; LIMITER_RING_LEN]; 2];
        self.pos = 0;
        self.gain = 1.0;
        self.release = if sample_rate.is_finite() && sample_rate > 0.0 {
            1.0 - (-1.0 / (0.1 * sample_rate as f32)).exp()
        } else {
            0.0
        };
        self.frame = 0;
        self.required = [1.0; LIMITER_RING_LEN];
        self.limit_until = 0;
    }

    /// Total latency added by the lookahead line, in samples.
    #[cfg(test)]
    pub fn lookahead_samples(&self) -> usize {
        self.lookahead
    }

    fn detect_peak(&self, pos: usize) -> f32 {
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

fn detector_taps(frac: f64) -> [f32; LIMITER_DETECT_TAPS] {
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

fn bessel_i0(x: f64) -> f64 {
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
fn limiter_sanitize(value: f32) -> f32 {
    if value.is_finite() && !value.is_subnormal() {
        value
    } else {
        0.0
    }
}

/// Tone layout crossfade length, matching the correction bypass ramp.
const TONE_CROSSFADE_MS: f32 = 10.0;

pub struct LiveChain {
    correction: CorrectionStage,
    correction_consumer: Consumer<CorrectionBank>,
    bypassed: Arc<AtomicBool>,
    tone_consumer: Consumer<TonePacket>,
    live_rate: Arc<AtomicU32>,
    tone: Box<EqEngine>,
    /// The engine the last tone change replaced. It fades out while
    /// `tone_mix < 1`, then stays parked until the next packet carries it back
    /// to the control thread, so the audio thread never frees an engine.
    tone_previous: Option<Box<EqEngine>>,
    tone_mix: f32,
    tone_fade_buffer: Vec<f32>,
    seen_seq: u64,
    headroom: ChainHeadroom,
    scratch: Vec<f32>,
    check: CheckStage,
    limiter: TruePeakLimiter,
    /// Active profile limiter ceiling as f32 bits, read once per block.
    limiter_ceiling_dbfs: Arc<AtomicU32>,
    volume: SoftwareVolume,
    clip_blocks: Arc<AtomicU32>,
}

/// True when any sample is at or past 0 dBFS, the level the output clips at.
fn reaches_full_scale(samples: &[f32]) -> bool {
    samples.iter().any(|sample| sample.abs() >= 1.0)
}

impl LiveChain {
    pub fn new(runtime: CorrectionRuntime) -> Self {
        let limiter = TruePeakLimiter::new(f64::from(runtime.stage.sample_rate()));
        let mut chain = Self {
            correction: runtime.stage,
            correction_consumer: runtime.consumer,
            bypassed: runtime.bypassed,
            tone_consumer: runtime.tone_consumer,
            live_rate: runtime.live_rate,
            tone: runtime.tone,
            tone_previous: None,
            tone_mix: 1.0,
            tone_fade_buffer: Vec::new(),
            seen_seq: 0,
            headroom: runtime.headroom,
            scratch: Vec::new(),
            check: CheckStage::new(runtime.check),
            limiter,
            limiter_ceiling_dbfs: runtime.limiter_ceiling_dbfs,
            volume: SoftwareVolume::new(
                runtime.software_volume,
                runtime.software_muted,
                runtime.hardware_volume,
                runtime.hardware_mute,
            ),
            clip_blocks: runtime.clip_blocks,
        };
        chain
            .correction
            .snap_headroom(chain.headroom.active_db, chain.headroom.bypass_db);
        chain
    }

    /// Run before the first callback (allocation is fine here).
    pub fn prepare(&mut self, sample_rate: f64, max_frames: usize) {
        let rate = sample_rate.round() as u32;
        // The control side builds at the probed session rate. If Core Audio
        // starts at another rate, rebuild locally so the tone matches.
        if self.tone.sample_rate().round() as u32 != rate {
            if let Ok(engine) = EqEngine::new(rate, 2, self.tone.settings().clone()) {
                *self.tone = engine;
            }
        }
        self.tone_previous = None;
        self.tone_mix = 1.0;
        // Tell the control side the real rate so its next publish matches.
        self.live_rate.store(rate, Ordering::Release);
        self.adopt_published();
        self.correction
            .snap_headroom(self.headroom.active_db, self.headroom.bypass_db);
        self.check.prepare(rate);
        self.limiter.prepare(sample_rate);
        self.volume.prepare(sample_rate);
        self.scratch = vec![0.0; max_frames.max(4096) * 2];
        self.tone_fade_buffer = vec![0.0; self.scratch.len()];
    }

    /// Adopt the newest correction bank and tone packet. Real-time safe.
    fn adopt_published(&mut self) {
        let bank = *self.correction_consumer.read();
        self.correction.set_bank_if_newer(bank);
        // A packet that arrives during a fade waits in the triple buffer; the
        // newest one is adopted once the fade ends. Only adopt a packet whose
        // engine matches the running rate, and take its headroom with it. A
        // mismatched packet is skipped whole (seq not advanced) so tone and
        // headroom stay consistent and a later matching packet is still adopted.
        if self.tone_mix < 1.0 {
            return;
        }
        let packet = self.tone_consumer.read();
        if packet.seq == self.seen_seq {
            return;
        }
        let Some(new) = packet.engine.as_ref() else {
            return;
        };
        if new.sample_rate() != self.tone.sample_rate() {
            return;
        }
        let Some(mut incoming) = packet.engine.take() else {
            return;
        };
        self.seen_seq = packet.seq;
        self.headroom = packet.headroom;
        // The emptied slot carries the parked engine back to the control
        // thread, which frees it.
        packet.engine = self.tone_previous.take();
        // Same layout: the state carries over and no fade is needed.
        let fade = !incoming.adopt_state_from(&mut self.tone);
        self.tone_previous = Some(std::mem::replace(&mut self.tone, incoming));
        if fade {
            self.tone_mix = 0.0;
        }
    }

    /// Apps -> Correction (with per-branch headroom) -> tone -> Check ->
    /// limiter -> software volume -> output. An oversized scratch fails open,
    /// passing through the limiter and software volume. Either way the output
    /// is metered for clipping.
    pub fn process(&mut self, input: &[f32], output: &mut [f32], frames: usize) {
        let ceiling_dbfs = f32::from_bits(self.limiter_ceiling_dbfs.load(Ordering::Relaxed));
        self.limiter.set_ceiling_dbfs(ceiling_dbfs);
        let count = frames * 2;
        if count > self.scratch.len() {
            let mut input_over = false;
            for (out, sample) in output[..count].iter_mut().zip(&input[..count]) {
                *out = *sample;
                if sample.abs() > 1.0 {
                    input_over = true;
                }
            }
            let pre_limiter_full = reaches_full_scale(&output[..count]);
            self.limiter.process(&mut output[..count]);
            self.volume.apply(&mut output[..count]);
            self.meter_clip(pre_limiter_full && !input_over);
            return;
        }
        let mut input_over = false;
        for (dst, sample) in self.scratch[..count].iter_mut().zip(&input[..count]) {
            *dst = *sample;
            if sample.abs() > 1.0 {
                input_over = true;
            }
        }
        self.adopt_published();
        let bypassed = self.bypassed.load(Ordering::Relaxed);
        let _ = self.correction.process_interleaved_with_headroom(
            &mut self.scratch[..count],
            bypassed,
            self.headroom.active_db,
            self.headroom.bypass_db,
        );
        self.process_tone(count);
        self.check.process(&mut self.scratch[..count]);
        let pre_limiter_full = reaches_full_scale(&self.scratch[..count]);
        self.limiter.process(&mut self.scratch[..count]);
        self.volume.apply(&mut self.scratch[..count]);
        output[..count].copy_from_slice(&self.scratch[..count]);
        self.meter_clip(pre_limiter_full && !input_over);
    }

    fn process_tone(&mut self, count: usize) {
        let step = 1.0 / (self.tone.sample_rate() * TONE_CROSSFADE_MS / 1_000.0).max(1.0);
        if self.tone_mix < 1.0 {
            if let Some(old) = self.tone_previous.as_deref_mut() {
                self.tone_fade_buffer[..count].copy_from_slice(&self.scratch[..count]);
                let _ = self.tone.process_interleaved(&mut self.scratch[..count]);
                let _ = old.process_interleaved(&mut self.tone_fade_buffer[..count]);
                let mut alpha = self.tone_mix;
                for (frame, old) in self.scratch[..count]
                    .chunks_mut(2)
                    .zip(self.tone_fade_buffer[..count].chunks(2))
                {
                    frame[0] = old[0] + alpha * (frame[0] - old[0]);
                    frame[1] = old[1] + alpha * (frame[1] - old[1]);
                    alpha = (alpha + step).min(1.0);
                }
                self.tone_mix = alpha;
            } else {
                self.tone_mix = 1.0;
                let _ = self.tone.process_interleaved(&mut self.scratch[..count]);
            }
        } else {
            let _ = self.tone.process_interleaved(&mut self.scratch[..count]);
        }
    }

    /// Total latency of the live chain: the active correction bank's latency
    /// plus the limiter lookahead.
    #[cfg(test)]
    pub fn latency_samples(&self) -> usize {
        self.correction.bank().latency_samples() + self.limiter.lookahead_samples()
    }

    /// Count one overshooting block. Real-time safe: one relaxed atomic add.
    fn meter_clip(&self, hit: bool) {
        if hit {
            self.clip_blocks.fetch_add(1, Ordering::Relaxed);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::correction_commands::CorrectionControl;
    use crate::test_alloc::assert_no_alloc;
    use nf_correction::{CorrectionSettings, CorrectionSource};
    use nf_eq::{Channel, FilterKind, GlobalEq, ParametricBand};

    const RATE: u32 = 44_100;

    fn peak_tone(gain_db: f32) -> GlobalEq {
        let mut eq = GlobalEq::default();
        eq.parametric.enabled = true;
        eq.parametric.bands = vec![ParametricBand {
            enabled: true,
            kind: FilterKind::Peaking,
            frequency_hz: 1_000.0,
            gain_db,
            q: 1.0,
            channel: Channel::Both,
        }];
        eq
    }

    fn setup(tone: GlobalEq) -> (CorrectionControl, LiveChain) {
        let mut control = CorrectionControl::default();
        control.set_tone(tone);
        let runtime = control.prepare_session(RATE).expect("session");
        let mut chain = LiveChain::new(runtime);
        chain.prepare(f64::from(RATE), 512);
        (control, chain)
    }

    /// Run one 512-frame block of a 1 kHz sine at 0.1 starting at block
    /// `index` (phase continuous across calls) and return its RMS.
    fn sine_block(chain: &mut LiveChain, index: usize) -> f32 {
        let mut input = vec![0.0_f32; 1024];
        for frame in 0..512 {
            let t = (index * 512 + frame) as f32 / chain.tone.sample_rate();
            let v = 0.1 * (2.0 * std::f32::consts::PI * 1_000.0 * t).sin();
            input[frame * 2] = v;
            input[frame * 2 + 1] = v;
        }
        let mut output = vec![0.0_f32; 1024];
        chain.process(&input, &mut output, 512);
        (output.iter().map(|s| s * s).sum::<f32>() / output.len() as f32).sqrt()
    }

    /// RMS of the last of `blocks` blocks.
    fn sine_rms(chain: &mut LiveChain, blocks: usize) -> f32 {
        (0..blocks).map(|i| sine_block(chain, i)).last().unwrap()
    }

    fn db(ratio: f32) -> f32 {
        20.0 * ratio.log10()
    }

    #[test]
    fn published_tone_is_audible_at_the_session_rate() {
        let (mut control, mut chain) = setup(GlobalEq::default());
        let flat = sine_rms(&mut chain, 20);
        assert!(db(flat / (0.1 / 2.0_f32.sqrt())).abs() < 0.1);

        control.set_tone(peak_tone(6.0));
        let headroom = control.snapshot().headroom_db;
        let boosted = sine_rms(&mut chain, 60);
        // +6 dB peak, minus whatever automatic headroom the chain applied.
        let gain = db(boosted / flat);
        assert!(
            (gain - (6.0 + headroom)).abs() < 0.3,
            "gain {gain} dB, headroom {headroom} dB"
        );
    }

    #[test]
    fn tone_and_headroom_are_adopted_in_the_same_block() {
        let (mut control, mut chain) = setup(GlobalEq::default());
        control.set_tone(peak_tone(12.0));
        let snapshot = control.snapshot();
        let (headroom, preamp) = (snapshot.headroom_db, snapshot.preamp_db);
        assert!(headroom < -6.0);
        assert_eq!(chain.headroom, ChainHeadroom::default());

        let seen_before = chain.seen_seq;
        let input = vec![0.0_f32; 1024];
        let mut output = vec![0.0_f32; 1024];
        chain.process(&input, &mut output, 512);
        assert_ne!(chain.seen_seq, seen_before);
        assert_eq!(
            chain.headroom.active_db.min(chain.headroom.bypass_db) + preamp,
            headroom
        );
        assert_eq!(chain.tone.settings().parametric.bands[0].gain_db, 12.0);
    }

    #[test]
    fn edit_is_heard_when_core_audio_rate_differs_from_the_probe() {
        let mut control = CorrectionControl::default();
        control.set_tone(GlobalEq::default());
        let runtime = control.prepare_session(44_100).expect("session");
        let mut chain = LiveChain::new(runtime);
        chain.prepare(48_000.0, 512);
        assert_eq!(chain.tone.sample_rate(), 48_000.0);
        let flat = sine_rms(&mut chain, 20);

        control.set_tone(peak_tone(6.0));
        let headroom = control.snapshot().headroom_db;
        let boosted = sine_rms(&mut chain, 60);
        assert_eq!(chain.tone.sample_rate(), 48_000.0);
        assert_eq!(
            chain.headroom.active_db + control.snapshot().preamp_db,
            headroom
        );
        let gain = db(boosted / flat);
        assert!(
            (gain - (6.0 + headroom)).abs() < 0.3,
            "gain {gain} dB, headroom {headroom} dB"
        );
    }

    #[test]
    fn same_layout_update_keeps_filter_state() {
        let (mut control, mut chain) = setup(peak_tone(6.0));
        for i in 0..40 {
            sine_block(&mut chain, i);
        }
        let steady = sine_block(&mut chain, 40);
        // Identical tone republished: with state carried over there is no
        // startup transient, so the first block matches steady state.
        control.set_tone(peak_tone(6.0));
        let after = sine_block(&mut chain, 41);
        assert!(db(after / steady).abs() < 0.1, "{}", db(after / steady));
        assert_eq!(chain.tone.stage_count(), 1);
    }

    fn render_step(chain: &mut LiveChain, frame: &mut usize) -> f32 {
        let rate = chain.tone.sample_rate();
        let mut input = vec![0.0_f32; 1_024];
        for index in 0..512 {
            let t = (*frame + index) as f32 / rate;
            let value = 0.2 * (2.0 * std::f32::consts::PI * 1_000.0 * t).sin();
            input[index * 2] = value;
            input[index * 2 + 1] = value;
        }
        *frame += 512;
        let mut output = vec![0.0_f32; 1_024];
        chain.process(&input, &mut output, 512);
        output
            .chunks(2)
            .zip(output.chunks(2).skip(1))
            .map(|(a, b)| (b[0] - a[0]).abs())
            .fold(0.0, f32::max)
    }

    #[test]
    fn tone_layout_change_crossfades_without_a_step() {
        let (mut control, mut chain) = setup(GlobalEq::default());
        let mut frame = 0;
        for _ in 0..10 {
            render_step(&mut chain, &mut frame);
        }
        let before = render_step(&mut chain, &mut frame);

        let mut tone = GlobalEq::default();
        tone.parametric.bands = vec![
            ParametricBand {
                enabled: true,
                kind: FilterKind::Peaking,
                frequency_hz: 120.0,
                gain_db: 6.0,
                q: 1.0,
                channel: Channel::Both,
            },
            ParametricBand {
                enabled: true,
                kind: FilterKind::Peaking,
                frequency_hz: 5_000.0,
                gain_db: -6.0,
                q: 3.0,
                channel: Channel::Right,
            },
        ];
        control.set_tone(tone);
        let mut transition = 0.0_f32;
        for _ in 0..3 {
            transition = transition.max(render_step(&mut chain, &mut frame));
        }
        for _ in 0..10 {
            render_step(&mut chain, &mut frame);
        }
        let after = render_step(&mut chain, &mut frame);
        let normal = before.max(after);
        assert!(
            transition <= normal * 1.1 + 1.0e-5,
            "tone layout change stepped {transition}, normal step {normal}"
        );
    }

    #[test]
    fn adopting_does_not_allocate_or_free_on_the_audio_thread() {
        let (mut control, mut chain) = setup(peak_tone(3.0));
        let input = vec![0.05_f32; 1024];
        let mut output = vec![0.0_f32; 1024];
        chain.process(&input, &mut output, 512);

        // Includes a layout change so both adoption paths are exercised.
        for (i, gain) in [4.0_f32, 5.0, 0.0, 6.0].into_iter().enumerate() {
            let mut tone = peak_tone(gain);
            if i == 2 {
                tone.parametric.bands.clear();
            }
            control.set_tone(tone);
            assert_no_alloc(|| chain.process(&input, &mut output, 512));
        }

        let loud = vec![2.0_f32; 1024];
        assert_no_alloc(|| chain.process(&loud, &mut output, 512));
    }

    fn alloc_signal_blocks(count: usize, burst_block: Option<usize>) -> Vec<Vec<f32>> {
        (0..count)
            .map(|block| {
                let mut samples = vec![0.0_f32; 1024];
                for frame in 0..512 {
                    let index = block * 512 + frame;
                    let t = index as f32 / RATE as f32;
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

    fn chain_with_correction() -> (CorrectionControl, LiveChain) {
        let mut control = CorrectionControl::default();
        control
            .set_settings(CorrectionSettings {
                enabled: true,
                source: CorrectionSource::Room,
                bands: vec![
                    ParametricBand {
                        enabled: true,
                        kind: FilterKind::Peaking,
                        frequency_hz: 80.0,
                        gain_db: 4.0,
                        q: 2.0,
                        channel: Channel::Both,
                    },
                    ParametricBand {
                        enabled: true,
                        kind: FilterKind::Peaking,
                        frequency_hz: 4_000.0,
                        gain_db: -6.0,
                        q: 3.0,
                        channel: Channel::Both,
                    },
                ],
                preamp_db: 0.0,
            })
            .expect("correction settings");
        control.set_tone(peak_tone(3.0));
        let runtime = control.prepare_session(RATE).expect("session");
        let mut chain = LiveChain::new(runtime);
        chain.prepare(f64::from(RATE), 512);
        (control, chain)
    }

    fn warm_chain(chain: &mut LiveChain) {
        let warm = vec![0.1_f32; 1024];
        let mut output = vec![0.0_f32; 1024];
        for _ in 0..8 {
            chain.process(&warm, &mut output, 512);
        }
    }

    #[test]
    fn live_chain_steady_state_does_not_allocate_or_free() {
        let (_control, mut chain) = chain_with_correction();
        warm_chain(&mut chain);
        let blocks = alloc_signal_blocks(4, Some(3));
        let mut output = vec![0.0_f32; 1024];
        assert_no_alloc(|| {
            for block in &blocks {
                chain.process(block, &mut output, 512);
            }
        });
        assert!(chain.limiter.gain < 1.0, "burst should drive the limiter");
        assert!(output.iter().all(|sample| sample.is_finite()));
    }

    #[test]
    fn correction_bank_published_mid_stream_does_not_allocate_or_free() {
        let (mut control, mut chain) = setup(GlobalEq::default());
        warm_chain(&mut chain);
        let initial_build = chain.correction.bank().build_id();
        control
            .set_settings(CorrectionSettings {
                enabled: true,
                source: CorrectionSource::Headphone,
                bands: vec![
                    ParametricBand {
                        enabled: true,
                        kind: FilterKind::Peaking,
                        frequency_hz: 120.0,
                        gain_db: 6.0,
                        q: 1.0,
                        channel: Channel::Both,
                    },
                    ParametricBand {
                        enabled: true,
                        kind: FilterKind::Peaking,
                        frequency_hz: 5_000.0,
                        gain_db: -6.0,
                        q: 3.0,
                        channel: Channel::Right,
                    },
                ],
                preamp_db: 0.0,
            })
            .expect("settings");
        let blocks = alloc_signal_blocks(4, Some(3));
        let mut output = vec![0.0_f32; 1024];
        assert_no_alloc(|| {
            for block in &blocks {
                chain.process(block, &mut output, 512);
            }
        });
        assert_ne!(chain.correction.bank().build_id(), initial_build);
        assert_eq!(chain.correction.bank().stage_count(), 2);
    }

    #[test]
    fn tone_layout_change_and_handback_do_not_allocate_or_free() {
        let (mut control, mut chain) = setup(GlobalEq::default());
        warm_chain(&mut chain);
        let mut layout_tone = GlobalEq::default();
        layout_tone.parametric.bands = vec![
            ParametricBand {
                enabled: true,
                kind: FilterKind::Peaking,
                frequency_hz: 120.0,
                gain_db: 6.0,
                q: 1.0,
                channel: Channel::Both,
            },
            ParametricBand {
                enabled: true,
                kind: FilterKind::Peaking,
                frequency_hz: 5_000.0,
                gain_db: -6.0,
                q: 3.0,
                channel: Channel::Right,
            },
        ];
        control.set_tone(layout_tone);
        let first_blocks = alloc_signal_blocks(1, Some(0));
        let mut output = vec![0.0_f32; 1024];
        assert_no_alloc(|| {
            chain.process(&first_blocks[0], &mut output, 512);
        });
        assert_eq!(chain.tone.stage_count(), 2);
        assert!(chain.tone_previous.is_some());
        assert_eq!(chain.tone_mix, 1.0);

        let mut same_layout = GlobalEq::default();
        same_layout.parametric.bands = vec![
            ParametricBand {
                enabled: true,
                kind: FilterKind::Peaking,
                frequency_hz: 120.0,
                gain_db: 9.0,
                q: 1.0,
                channel: Channel::Both,
            },
            ParametricBand {
                enabled: true,
                kind: FilterKind::Peaking,
                frequency_hz: 5_000.0,
                gain_db: -3.0,
                q: 3.0,
                channel: Channel::Right,
            },
        ];
        control.set_tone(same_layout);
        let next_blocks = alloc_signal_blocks(2, Some(1));
        let mut output = vec![0.0_f32; 1024];
        assert_no_alloc(|| {
            for block in &next_blocks {
                chain.process(block, &mut output, 512);
            }
        });
        assert_eq!(chain.tone.settings().parametric.bands[0].gain_db, 9.0);
        assert!(chain.tone_previous.is_some());
        assert!(
            chain.tone_consumer.read().engine.is_some(),
            "the parked engine should be handed back through the next packet"
        );
    }

    #[test]
    fn same_layout_tone_update_does_not_allocate_or_free() {
        let (mut control, mut chain) = setup(peak_tone(3.0));
        warm_chain(&mut chain);
        control.set_tone(peak_tone(6.0));
        let blocks = alloc_signal_blocks(3, Some(2));
        let mut output = vec![0.0_f32; 1024];
        assert_no_alloc(|| {
            for block in &blocks {
                chain.process(block, &mut output, 512);
            }
        });
        assert_eq!(chain.tone.settings().parametric.bands[0].gain_db, 6.0);
        assert_eq!(chain.tone_mix, 1.0);
        assert!(chain.tone_previous.is_some());
    }

    #[test]
    fn limiter_ceiling_change_does_not_allocate_or_free() {
        let mut control = CorrectionControl::default();
        let ceiling = control.limiter_ceiling_flag();
        let runtime = control.prepare_session(RATE).expect("session");
        let mut chain = LiveChain::new(runtime);
        chain.prepare(f64::from(RATE), 512);
        warm_chain(&mut chain);
        ceiling.store((-6.0_f32).to_bits(), Ordering::Relaxed);
        let blocks = alloc_signal_blocks(4, Some(1));
        let mut output = vec![0.0_f32; 1024];
        assert_no_alloc(|| {
            for block in &blocks {
                chain.process(block, &mut output, 512);
            }
        });
        let limit = limiter_ceiling_gain(-6.0);
        assert!(
            output
                .iter()
                .all(|sample| sample.is_finite() && sample.abs() <= limit + 1e-5),
            "a -6 dB ceiling must bound the output"
        );
        assert!(chain.limiter.gain < 1.0);
    }

    #[test]
    fn oversized_fail_open_path_does_not_allocate_or_free() {
        let (_control, mut chain) = setup(GlobalEq::default());
        warm_chain(&mut chain);
        let frames = 5_000;
        let mut input = vec![0.0_f32; frames * 2];
        for frame in 0..frames {
            let t = frame as f32 / RATE as f32;
            let mut left = 0.98 * (2.0 * std::f32::consts::PI * 997.0 * t).sin();
            let mut right = 0.95 * (2.0 * std::f32::consts::PI * 1499.0 * t + 0.5).sin();
            if (2_000..3_000).contains(&frame) {
                left = if (frame / 8) % 2 == 0 { 2.0 } else { -2.0 };
                right = -left;
            }
            input[frame * 2] = left;
            input[frame * 2 + 1] = right;
        }
        let mut output = vec![0.0_f32; frames * 2];
        assert!(frames * 2 > chain.scratch.len());
        assert_no_alloc(|| {
            for _ in 0..2 {
                chain.process(&input, &mut output, frames);
            }
        });
        assert!(chain.limiter.gain < 1.0);
        assert!(output
            .iter()
            .all(|sample| sample.is_finite() && sample.abs() <= 1.0 + 1e-5));
    }

    #[test]
    fn true_peak_limiter_process_does_not_allocate_or_free() {
        let mut limiter = TruePeakLimiter::new(f64::from(RATE));
        limiter.set_ceiling_dbfs(-3.0);
        let ceiling = limiter_ceiling_gain(-3.0);
        let mut warm = vec![2.0_f32; 1024];
        for _ in 0..2 {
            limiter.process(&mut warm);
        }
        let mut blocks: Vec<Vec<f32>> = (0..4)
            .map(|block| {
                let mut samples = vec![0.0_f32; 1024];
                for frame in 0..512 {
                    let index = block * 512 + frame;
                    let t = index as f32 / RATE as f32;
                    samples[frame * 2] = 2.0 * (2.0 * std::f32::consts::PI * 997.0 * t).sin();
                    samples[frame * 2 + 1] = 2.0 * (2.0 * std::f32::consts::PI * 1499.0 * t).sin();
                }
                samples
            })
            .collect();
        assert_no_alloc(|| {
            for block in &mut blocks {
                limiter.process(block);
            }
        });
        assert!(limiter.gain < 1.0);
        assert!(blocks
            .iter()
            .flatten()
            .all(|sample| { sample.is_finite() && sample.abs() <= ceiling + 1e-5 }));
    }

    fn oversampled_peak_4x(signal: &[f32]) -> f32 {
        let frames = signal.len() / 2;
        let mut peak = 0.0_f32;
        for phase in 0..LIMITER_DETECT_PHASES {
            let taps = detector_taps(phase as f64 / LIMITER_DETECT_PHASES as f64);
            for frame in 0..frames {
                let mut sum = 0.0_f64;
                for (tap_index, tap) in taps.iter().enumerate() {
                    if frame >= tap_index {
                        sum += f64::from(*tap) * f64::from(signal[(frame - tap_index) * 2]);
                    }
                }
                peak = peak.max(sum.abs() as f32);
            }
        }
        peak
    }

    #[test]
    fn limiter_ceiling_clamps_and_falls_back() {
        assert_eq!(sanitize_limiter_ceiling_dbfs(-0.3), -0.3);
        assert_eq!(sanitize_limiter_ceiling_dbfs(0.0), 0.0);
        assert_eq!(sanitize_limiter_ceiling_dbfs(-20.0), -12.0);
        assert_eq!(sanitize_limiter_ceiling_dbfs(2.0), 0.0);
        assert_eq!(sanitize_limiter_ceiling_dbfs(f32::NAN), -0.3);
        assert_eq!(sanitize_limiter_ceiling_dbfs(f32::INFINITY), -0.3);
        assert_eq!(limiter_ceiling_gain(0.0), 1.0);
        assert!((limiter_ceiling_gain(-0.3) - 0.966_051).abs() < 1e-6);
    }

    #[test]
    fn live_chain_limiter_follows_the_shared_ceiling() {
        let mut control = CorrectionControl::default();
        let ceiling = control.limiter_ceiling_flag();
        let runtime = control.prepare_session(RATE).expect("session");
        let mut chain = LiveChain::new(runtime);
        chain.prepare(f64::from(RATE), 512);
        assert_eq!(
            f32::from_bits(ceiling.load(Ordering::Relaxed)),
            DEFAULT_LIMITER_CEILING_DBFS
        );
        ceiling.store((-6.0_f32).to_bits(), Ordering::Relaxed);
        let mut output = vec![0.0_f32; 1024];
        for _ in 0..4 {
            chain.process(&vec![1.0_f32; 1024], &mut output, 512);
        }
        let limit = limiter_ceiling_gain(-6.0);
        assert!(output
            .iter()
            .all(|sample| sample.is_finite() && sample.abs() <= limit + 1e-6));
        assert!(output.iter().any(|sample| sample.abs() > limit * 0.9));
    }

    #[test]
    fn latency_reports_correction_delay_and_limiter_lookahead() {
        assert_eq!(chain_latency_samples(44_100.0, 0), 66);
        assert_eq!(chain_latency_samples(44_100.0, 24), 24 + 66);
        assert_eq!(chain_latency_samples(48_000.0, 0), 72);
        assert_eq!(chain_latency_samples(48_000.0, 24), 24 + 72);

        let (mut control, mut chain) = setup(GlobalEq::default());
        assert_eq!(chain.latency_samples(), 66);
        control.set_channel_delay([1.0, 0.0]).expect("delay");
        let input = vec![0.0_f32; 1024];
        let mut output = vec![0.0_f32; 1024];
        chain.process(&input, &mut output, 512);
        assert_eq!(chain.latency_samples(), 24 + 66);
    }

    #[test]
    fn limiter_is_bit_identical_below_the_ceiling_apart_from_lookahead() {
        for ceiling_dbfs in [0.0_f32, -0.3] {
            let mut limiter = TruePeakLimiter::new(48_000.0);
            limiter.set_ceiling_dbfs(ceiling_dbfs);
            let lookahead = limiter.lookahead_samples();
            let mut input = Vec::new();
            for frame in 0..1_024 {
                let left = (frame as f32 * 0.13).sin() * 0.8;
                let right = (frame as f32 * 0.31).cos() * 0.8;
                input.extend_from_slice(&[left, right]);
            }
            let mut output = input.clone();
            limiter.process(&mut output);
            assert_eq!(limiter.gain, 1.0);
            assert!(output[..lookahead * 2].iter().all(|sample| *sample == 0.0));
            for (delayed, original) in output[lookahead * 2..].iter().zip(input.iter()) {
                assert_eq!(delayed.to_bits(), original.to_bits());
            }
        }
    }

    #[test]
    fn limiter_catches_a_smaller_peak_just_before_a_larger_one() {
        // The larger peak arrives while the gain is still ramping toward the
        // smaller one's requirement, with a shallower slope of its own.
        for ceiling_dbfs in [0.0_f32, -0.3] {
            let ceiling = limiter_ceiling_gain(ceiling_dbfs);
            let mut limiter = TruePeakLimiter::new(48_000.0);
            limiter.set_ceiling_dbfs(ceiling_dbfs);
            let lookahead = limiter.lookahead_samples();
            let mut samples = vec![0.0_f32; 4_000 * 2];
            for (frame, amplitude) in [(1_000, 1.2_f32), (1_060, 1.25)] {
                samples[frame * 2] = amplitude;
                samples[frame * 2 + 1] = amplitude;
            }
            limiter.process(&mut samples);
            for frame in [1_000, 1_060] {
                let out = samples[(frame + lookahead) * 2].abs();
                assert!(
                    out <= ceiling,
                    "peak at frame {frame} came out at {out}, ceiling {ceiling} ({ceiling_dbfs} dBTP)"
                );
            }
            assert!(samples.iter().all(|sample| sample.abs() <= ceiling));
        }
    }

    #[test]
    fn true_peak_limiter_holds_inter_sample_overs_below_the_ceiling() {
        const RATE: f32 = 48_000.0;
        let frames = 4_000;
        let mut signal = Vec::with_capacity(frames * 2);
        for frame in 0..frames {
            let phase = std::f32::consts::FRAC_PI_2 * frame as f32 + std::f32::consts::FRAC_PI_4;
            let value = phase.sin();
            signal.extend_from_slice(&[value, value]);
        }
        let input_peak = oversampled_peak_4x(&signal);
        assert!(
            input_peak > 0.99,
            "fs/4 at 45 degrees really overshoots: {input_peak}"
        );
        for ceiling_dbfs in [0.0_f32, -0.3] {
            let ceiling = limiter_ceiling_gain(ceiling_dbfs);
            let mut limiter = TruePeakLimiter::new(f64::from(RATE));
            limiter.set_ceiling_dbfs(ceiling_dbfs);
            let mut limited = signal.clone();
            limiter.process(&mut limited);
            let output_peak = oversampled_peak_4x(&limited);
            eprintln!(
                "true peak fs/4 45 deg: in {input_peak} out {output_peak} ceiling {ceiling} ({ceiling_dbfs} dBTP)"
            );
            assert!(
                output_peak <= ceiling,
                "true peak {output_peak} above ceiling {ceiling} ({ceiling_dbfs} dBTP)"
            );
        }
    }

    #[test]
    fn limiter_bounds_a_two_times_sine_with_low_distortion() {
        const RATE: f32 = 48_000.0;
        let frames = RATE as usize;
        let mut signal = Vec::with_capacity(frames * 2);
        for frame in 0..frames {
            let t = frame as f32 / RATE;
            let value = 2.0 * (2.0 * std::f32::consts::PI * 1_000.0 * t).sin();
            signal.extend_from_slice(&[value, value]);
        }
        let mut limiter = TruePeakLimiter::new(f64::from(RATE));
        let ceiling = limiter_ceiling_gain(DEFAULT_LIMITER_CEILING_DBFS);
        let lookahead = limiter.lookahead_samples();
        let mut limited = signal.clone();
        limiter.process(&mut limited);
        let (max_index, max_sample) =
            limited
                .iter()
                .enumerate()
                .fold((0, 0.0_f32), |(index, max), (at, sample)| {
                    if sample.abs() > max {
                        (at, sample.abs())
                    } else {
                        (index, max)
                    }
                });
        eprintln!(
            "max limited sample {max_sample} at {max_index} ceiling {ceiling} \
             ({DEFAULT_LIMITER_CEILING_DBFS} dBTP)"
        );
        assert!(limited.iter().all(|sample| sample.abs() <= ceiling));

        let clipped: Vec<f32> = signal
            .iter()
            .map(|sample| sample.clamp(-1.0, 1.0))
            .collect();
        let start = (RATE * 0.05) as usize + lookahead;
        let count = frames - start;
        let harmonic = |samples: &[f32], frequency: f64| -> f64 {
            let mut real = 0.0;
            let mut imaginary = 0.0;
            for index in 0..count {
                let time = (start + index) as f64 / RATE as f64;
                let angle = 2.0 * std::f64::consts::PI * frequency * time;
                let value = samples[(start + index) * 2] as f64;
                real += value * angle.cos();
                imaginary += value * angle.sin();
            }
            2.0 * (real * real + imaginary * imaginary).sqrt() / count as f64
        };
        let thd = |samples: &[f32]| -> f64 {
            let fundamental = harmonic(samples, 1_000.0);
            let mut power = 0.0;
            for multiple in 2..=10 {
                let amplitude = harmonic(samples, 1_000.0 * multiple as f64);
                power += amplitude * amplitude;
            }
            power.sqrt() / fundamental
        };
        let limited_thd = thd(&limited);
        let clipped_thd = thd(&clipped);
        eprintln!(
            "limiter THD 1 kHz +6 dB: {limited_thd:.6} ({:.3}%)",
            100.0 * limited_thd
        );
        assert!(limited_thd < 0.01, "limited THD {limited_thd}");
        assert!(
            clipped_thd > 0.2,
            "hard clip THD {clipped_thd} proves the difference"
        );
    }

    #[test]
    fn limiter_uses_the_same_gain_for_both_channels() {
        let mut limiter = TruePeakLimiter::new(48_000.0);
        let ceiling = limiter_ceiling_gain(DEFAULT_LIMITER_CEILING_DBFS);
        let lookahead = limiter.lookahead_samples();
        let mut input = Vec::new();
        for _ in 0..512 {
            input.extend_from_slice(&[2.0_f32, 0.5_f32]);
        }
        let mut output = input.clone();
        limiter.process(&mut output);
        for frame in output.chunks(2).skip(lookahead) {
            assert!((frame[0] - frame[1] * 4.0).abs() < 1e-4);
            assert!(frame[0].abs() <= ceiling + 1e-6 && frame[1].abs() <= ceiling + 1e-6);
        }
    }

    #[test]
    fn limiter_releases_to_unity_after_a_burst() {
        let mut limiter = TruePeakLimiter::new(48_000.0);
        let mut burst = vec![1.2_f32; 480 * 2];
        limiter.process(&mut burst);
        assert!(limiter.gain < 1.0, "burst gain {}", limiter.gain);
        let mut silence = vec![0.0_f32; 48_000 * 2];
        limiter.process(&mut silence);
        assert_eq!(limiter.gain, 1.0);
    }

    #[test]
    fn limiter_attack_is_smooth_over_the_lookahead() {
        let mut limiter = TruePeakLimiter::new(48_000.0);
        let mut input = Vec::new();
        for frame in 0..2_048 {
            let value =
                2.0 * (2.0 * std::f32::consts::PI * 1_000.0 * frame as f32 / 48_000.0).sin();
            input.extend_from_slice(&[value, value]);
        }
        let mut output = input.clone();
        limiter.process(&mut output);
        let max_step = output
            .chunks(2)
            .skip(limiter.lookahead_samples())
            .zip(output.chunks(2).skip(limiter.lookahead_samples() + 1))
            .map(|(a, b)| (b[0] - a[0]).abs())
            .fold(0.0_f32, f32::max);
        let normal_step = 2.0 * 2.0 * std::f32::consts::PI * 1_000.0 / 48_000.0;
        assert!(
            max_step < normal_step * 1.05,
            "limiter attack stepped {max_step}, sine {normal_step}"
        );
    }

    #[test]
    fn limiter_turns_non_finite_samples_into_silence() {
        let mut limiter = TruePeakLimiter::new(48_000.0);
        let mut input = vec![
            f32::NAN,
            f32::INFINITY,
            f32::NEG_INFINITY,
            f32::MIN_POSITIVE / 2.0,
            f32::NAN,
            f32::INFINITY,
            -f32::INFINITY,
            0.0,
        ];
        limiter.process(&mut input);
        let lookahead = limiter.lookahead_samples();
        let mut tail = vec![0.0_f32; lookahead * 2];
        limiter.process(&mut tail);
        assert!(input.iter().all(|sample| *sample == 0.0));
        assert!(tail.iter().all(|sample| *sample == 0.0));
    }

    #[test]
    fn a_boosted_mix_is_limited_at_full_scale() {
        let (control, mut chain) = setup(GlobalEq::default());
        let clips = control.clip_counter();
        let mut output = vec![0.0_f32; 1024];
        let boosted = vec![2.0_f32; 1024];
        chain.process(&boosted, &mut output, 512);
        assert!(output.iter().all(|sample| sample.abs() <= 1.0));
        assert!(output
            .iter()
            .all(|sample| sample.abs() < 1.0 || sample == &0.0));
        assert_eq!(clips.load(Ordering::Relaxed), 0);
    }

    #[test]
    fn output_at_full_scale_counts_a_clipped_block_without_allocating() {
        let (control, mut chain) = setup(GlobalEq::default());
        let clips = control.clip_counter();
        let mut output = vec![0.0_f32; 1024];
        chain.process(&vec![0.5_f32; 1024], &mut output, 512);
        assert_eq!(clips.load(Ordering::Relaxed), 0);

        // A limited input past full scale stays under full scale and is not counted.
        let loud = vec![1.2_f32; 1024];
        assert_no_alloc(|| chain.process(&loud, &mut output, 512));
        assert!(!reaches_full_scale(&output));
        assert_eq!(clips.load(Ordering::Relaxed), 0);

        // The oversized fail-open path is limited too.
        let big = vec![-1.5_f32; 20_000];
        let mut out = vec![0.0_f32; 20_000];
        chain.process(&big, &mut out, 10_000);
        assert_eq!(clips.load(Ordering::Relaxed), 0);
        assert!(!reaches_full_scale(&out));
        assert!(!reaches_full_scale(&[0.999, -0.999, 0.0]));
        assert!(reaches_full_scale(&[0.0, -1.0]));
    }

    #[test]
    fn input_at_full_scale_through_a_flat_chain_counts_clipping() {
        let (control, mut chain) = setup(GlobalEq::default());
        let clips = control.clip_counter();
        let mut output = vec![0.0_f32; 1024];
        chain.process(&vec![1.0_f32; 1024], &mut output, 512);
        assert_eq!(clips.load(Ordering::Relaxed), 1);
        // Oversized path: exactly full scale counts.
        let mut big = vec![1.0_f32; 10_000];
        let mut out = vec![0.0_f32; 10_000];
        chain.process(&big, &mut out, 5_000);
        assert_eq!(clips.load(Ordering::Relaxed), 2);
        // Above full scale does not count.
        big.fill(1.1);
        chain.process(&big, &mut out, 5_000);
        assert_eq!(clips.load(Ordering::Relaxed), 2);
    }

    #[test]
    fn a_chain_boost_overshoot_with_full_scale_input_inside_bounds_counts_clipping() {
        use crate::check_commands::CheckSettings;
        let mut control = CorrectionControl::default();
        control.set_tone(GlobalEq::default());
        control
            .check
            .set(CheckSettings {
                offset_db: 6.0,
                ..CheckSettings::default()
            })
            .expect("check");
        let runtime = control.prepare_session(RATE).expect("session");
        let mut chain = LiveChain::new(runtime);
        chain.prepare(f64::from(RATE), 512);
        let clips = control.clip_counter();
        let mut output = vec![0.0_f32; 1024];
        let input = vec![0.9_f32; 1024];
        for _ in 0..4 {
            chain.process(&input, &mut output, 512);
        }
        assert!(output.iter().all(|sample| sample.abs() <= 1.0));
        assert!(clips.load(Ordering::Relaxed) > 0);
    }

    #[test]
    fn a_device_owned_volume_leaves_the_chain_at_unity_and_clip_still_counts() {
        let mut control = CorrectionControl::default();
        control.set_software_volume(0.55).unwrap();
        control.set_hardware_controls(true, true);
        let runtime = control.prepare_session(RATE).expect("session");
        let mut chain = LiveChain::new(runtime);
        chain.prepare(f64::from(RATE), 512);
        let clips = control.clip_counter();
        let mut output = vec![0.0_f32; 1024];
        chain.process(&vec![1.0_f32; 1024], &mut output, 512);
        // The limiter lookahead leaves the first frames silent; the true-peak
        // limiter then holds the constant full-scale input at its -0.3 dBTP
        // target instead of passing 1.0.
        let ceiling = limiter_ceiling_gain(DEFAULT_LIMITER_CEILING_DBFS);
        let latency = chain.latency_samples() * 2;
        assert!(output[..latency].iter().all(|sample| *sample == 0.0));
        assert!(output[latency..]
            .iter()
            .all(|sample| { sample.abs() <= ceiling && sample.abs() > 0.8 }));
        assert_eq!(clips.load(Ordering::Relaxed), 1);
    }

    /// The Check stage on offline buffers through the whole chain.
    mod check {
        use super::*;
        use crate::check_commands::{CheckDevice, CheckMix, CheckSettings};

        const RATE: u32 = 48_000;

        fn chain_with(tone: GlobalEq) -> (CorrectionControl, LiveChain) {
            let mut control = CorrectionControl::default();
            control.set_tone(tone);
            let runtime = control.prepare_session(RATE).expect("session");
            let mut chain = LiveChain::new(runtime);
            chain.prepare(f64::from(RATE), 512);
            (control, chain)
        }

        fn check(control: &mut CorrectionControl, settings: CheckSettings) {
            control.check.set(settings).expect("check");
        }

        fn mix(mix: CheckMix) -> CheckSettings {
            CheckSettings {
                mix,
                ..CheckSettings::default()
            }
        }

        fn device(id: &str) -> CheckSettings {
            CheckSettings {
                device: Some(CheckDevice::BuiltIn { id: id.to_string() }),
                ..CheckSettings::default()
            }
        }

        /// Run `blocks` blocks of 512 frames and return the last output block.
        /// `left`/`right` generate a sample from the absolute frame index.
        fn run(
            chain: &mut LiveChain,
            blocks: usize,
            left: impl Fn(usize) -> f32,
            right: impl Fn(usize) -> f32,
        ) -> Vec<f32> {
            let mut output = vec![0.0_f32; 1024];
            for block in 0..blocks {
                let mut input = vec![0.0_f32; 1024];
                for frame in 0..512 {
                    let n = block * 512 + frame;
                    input[frame * 2] = left(n);
                    input[frame * 2 + 1] = right(n);
                }
                chain.process(&input, &mut output, 512);
            }
            output
        }

        fn sine(hz: f32, amplitude: f32) -> impl Fn(usize) -> f32 {
            move |n| amplitude * (2.0 * std::f32::consts::PI * hz * n as f32 / RATE as f32).sin()
        }

        fn channel_rms(block: &[f32], channel: usize) -> f32 {
            let sum: f32 = block.iter().skip(channel).step_by(2).map(|s| s * s).sum();
            (sum / (block.len() / 2) as f32).sqrt()
        }

        #[test]
        fn idle_check_is_bit_exact_and_returns_to_it_after_clear() {
            let (mut control, mut chain) = chain_with(GlobalEq::default());
            let left =
                |n: i64| 0.3 * (2.0 * std::f32::consts::PI * 440.0 * n as f32 / RATE as f32).sin();
            let right =
                |n: i64| 0.2 * (2.0 * std::f32::consts::PI * 660.0 * n as f32 / RATE as f32).sin();
            let latency = chain.latency_samples() as i64;
            let mut frame = 0_i64;
            let mut run_expected =
                |chain: &mut LiveChain, blocks: usize, verify: bool| -> Vec<f32> {
                    let mut output = vec![0.0_f32; 1_024];
                    for block in 0..blocks {
                        let mut input = vec![0.0_f32; 1_024];
                        for index in 0..512 {
                            let n = frame + (block * 512 + index) as i64;
                            input[index * 2] = left(n);
                            input[index * 2 + 1] = right(n);
                        }
                        chain.process(&input, &mut output, 512);
                    }
                    let end = frame + blocks as i64 * 512;
                    let expected: Vec<f32> = (0..512)
                        .flat_map(|index| {
                            let n = end - 512 + index as i64 - latency;
                            [left(n), right(n)]
                        })
                        .collect();
                    frame = end;
                    if verify {
                        assert_eq!(output, expected);
                    }
                    output
                };

            // Fill the delay line, then the idle path is exactly the delayed
            // input apart from the fixed latency.
            run_expected(&mut chain, 1, false);
            run_expected(&mut chain, 1, false);
            run_expected(&mut chain, 1, true);
            check(
                &mut control,
                CheckSettings {
                    mix: CheckMix::Mono,
                    ..device("phone")
                },
            );
            let _ = run_expected(&mut chain, 11, false);
            control.check.clear();
            // Ramps are 15 ms; 10 blocks is over 100 ms.
            let _ = run_expected(&mut chain, 11, false);
            run_expected(&mut chain, 1, true);
        }

        #[test]
        fn mono_sums_both_channels_to_both_sides() {
            let (mut control, mut chain) = chain_with(GlobalEq::default());
            check(&mut control, mix(CheckMix::Mono));
            let out = run(&mut chain, 4, |_| 0.4, |_| 0.0);
            assert!(
                out.iter().all(|s| (s - 0.2).abs() < 1e-6),
                "{:?}",
                &out[..4]
            );
        }

        #[test]
        fn solo_plays_one_channel_and_silences_the_other() {
            let (mut control, mut chain) = chain_with(GlobalEq::default());
            check(&mut control, mix(CheckMix::Left));
            let out = run(&mut chain, 4, |_| 0.4, |_| 0.3);
            assert!(out
                .chunks(2)
                .all(|f| (f[0] - 0.4).abs() < 1e-6 && f[1] == 0.0));
            check(&mut control, mix(CheckMix::Right));
            let out = run(&mut chain, 4, |_| 0.4, |_| 0.3);
            assert!(out
                .chunks(2)
                .all(|f| f[0] == 0.0 && (f[1] - 0.3).abs() < 1e-6));
        }

        #[test]
        fn level_offset_attenuates_by_the_requested_db() {
            let (mut control, mut chain) = chain_with(GlobalEq::default());
            check(
                &mut control,
                CheckSettings {
                    offset_db: -12.0,
                    ..CheckSettings::default()
                },
            );
            let out = run(&mut chain, 4, |_| 0.5, |_| -0.5);
            let expected = 0.5 * 10.0_f32.powf(-12.0 / 20.0);
            assert!(out
                .chunks(2)
                .all(|f| (f[0] - expected).abs() < 1e-5 && (f[1] + expected).abs() < 1e-5));
        }

        #[test]
        fn device_filters_shape_the_spectrum() {
            // The phone model cuts deep bass and keeps the mids.
            let level = |hz: f32| {
                let (mut control, mut chain) = chain_with(GlobalEq::default());
                check(&mut control, device("phone"));
                channel_rms(&run(&mut chain, 40, sine(hz, 0.1), sine(hz, 0.1)), 0)
            };
            let (bass, mids) = (level(60.0), level(2_000.0));
            assert!(
                20.0 * (bass / mids).log10() < -30.0,
                "bass {bass}, mids {mids}"
            );
        }

        #[test]
        fn check_runs_after_tone() {
            // A left-only tone boost, then mono: both outputs carry the same
            // sum. Were Check before tone, only the left would be boosted.
            let mut tone = GlobalEq::default();
            tone.parametric.bands.push(ParametricBand {
                enabled: true,
                kind: FilterKind::Peaking,
                frequency_hz: 1_000.0,
                gain_db: 12.0,
                q: 1.0,
                channel: Channel::Left,
            });
            let (mut control, mut chain) = chain_with(tone);
            check(&mut control, mix(CheckMix::Mono));
            let out = run(&mut chain, 40, sine(1_000.0, 0.05), sine(1_000.0, 0.05));
            assert!(out.chunks(2).all(|f| f[0] == f[1]));
            // The left-only tone (less its headroom) shaped the sum Check made.
            let unity = 0.05 / 2.0_f32.sqrt();
            let ratio = channel_rms(&out, 0) / unity;
            assert!(
                (ratio - 1.0).abs() > 0.2,
                "tone did not reach Check: {ratio}"
            );
        }

        #[test]
        fn safety_clip_bounds_a_check_boost() {
            let (mut control, mut chain) = chain_with(GlobalEq::default());
            check(
                &mut control,
                CheckSettings {
                    offset_db: 6.0,
                    ..CheckSettings::default()
                },
            );
            let ceiling = limiter_ceiling_gain(DEFAULT_LIMITER_CEILING_DBFS);
            let out = run(&mut chain, 4, |_| 0.9, |_| -0.9);
            assert!(out
                .chunks(2)
                .all(|f| { f[0] > 0.8 && f[0] <= ceiling && (f[0] + f[1]).abs() < 1.0e-4 }));
        }

        #[test]
        fn switching_devices_never_steps_the_output() {
            let (mut control, mut chain) = chain_with(GlobalEq::default());
            let tone = sine(300.0, 0.2);
            let mut frame = 0;
            // Largest sample-to-sample change of the next block, phase continuous.
            let mut next_step = |chain: &mut LiveChain| {
                let offset = frame;
                frame += 512;
                let block = run(chain, 1, |n| tone(offset + n), |n| tone(offset + n));
                block
                    .chunks(2)
                    .zip(block.chunks(2).skip(1))
                    .map(|(a, b)| (b[0] - a[0]).abs())
                    .fold(0.0_f32, f32::max)
            };
            check(&mut control, device("club"));
            for _ in 0..20 {
                next_step(&mut chain);
            }
            let bound = next_step(&mut chain) * 1.5 + 0.02;
            for next in ["phone", "cube", "car"] {
                check(&mut control, device(next));
                for _ in 0..6 {
                    let step = next_step(&mut chain);
                    assert!(step <= bound, "{next}: step {step} > {bound}");
                }
            }
            control.check.clear();
            for _ in 0..6 {
                let step = next_step(&mut chain);
                assert!(step <= bound, "clear: step {step} > {bound}");
            }
        }

        #[test]
        fn adopting_check_changes_does_not_allocate_or_free() {
            let (mut control, mut chain) = chain_with(GlobalEq::default());
            let input = vec![0.05_f32; 1024];
            let mut output = vec![0.0_f32; 1024];
            let changes = [
                device("laptop"),
                CheckSettings {
                    mix: CheckMix::Mono,
                    ..device("laptop")
                },
                device("tv"),
                CheckSettings {
                    offset_db: -6.0,
                    ..CheckSettings::default()
                },
                CheckSettings::default(),
            ];
            for settings in changes {
                check(&mut control, settings);
                // Enough blocks to fade out, swap and fade in.
                assert_no_alloc(|| {
                    for _ in 0..8 {
                        chain.process(&input, &mut output, 512);
                    }
                });
            }
        }

        #[test]
        fn engine_built_for_another_rate_is_rebuilt_in_prepare() {
            let mut control = CorrectionControl::default();
            control.check.set(device("earbuds")).expect("earbuds");
            let runtime = control.prepare_session(44_100).expect("session");
            let mut chain = LiveChain::new(runtime);
            chain.prepare(96_000.0, 512);
            let rate = chain.check.engine.as_ref().map(|e| e.sample_rate());
            assert_eq!(rate, Some(96_000.0));
            assert_eq!(chain.check.wet, 1.0);
        }
    }
}

#[cfg(test)]
mod software_volume_tests {
    use super::*;

    const RATE: f64 = 44_100.0;

    fn volume(level: f32) -> (Arc<AtomicU32>, SoftwareVolume) {
        let shared = Arc::new(AtomicU32::new(level.to_bits()));
        let mut stage = SoftwareVolume::new(
            Arc::clone(&shared),
            Arc::new(AtomicBool::new(false)),
            Arc::new(AtomicBool::new(false)),
            Arc::new(AtomicBool::new(false)),
        );
        stage.prepare(RATE);
        (shared, stage)
    }

    fn block(seed: usize) -> Vec<f32> {
        (0..1024)
            .map(|i| ((seed * 1024 + i) as f32 * 0.37).sin() * 0.9)
            .collect()
    }

    #[test]
    fn unity_is_bit_exact_once_settled() {
        let (_, mut stage) = volume(1.0);
        for seed in 0..4 {
            let input = block(seed);
            let mut samples = input.clone();
            stage.apply(&mut samples);
            assert_eq!(samples, input);
        }
    }

    #[test]
    fn zero_level_is_silence_once_settled() {
        let (_, mut stage) = volume(0.0);
        for seed in 0..40 {
            let mut samples = block(seed);
            stage.apply(&mut samples);
            if seed >= 20 {
                assert!(samples.iter().all(|s| *s == 0.0), "block {seed} not silent");
            }
        }
    }

    #[test]
    fn never_exceeds_input_magnitude() {
        let (_, mut stage) = volume(0.6);
        for seed in 0..8 {
            let input = block(seed);
            let mut samples = input.clone();
            stage.apply(&mut samples);
            for (out, original) in samples.iter().zip(&input) {
                assert!(out.abs() <= original.abs(), "{out} > {original}");
            }
        }
    }

    #[test]
    fn taper_is_level_squared_when_settled() {
        let (_, mut stage) = volume(0.5);
        let mut samples = vec![1.0_f32; 16_384];
        stage.apply(&mut samples);
        assert_eq!(*samples.last().unwrap(), 0.25);
    }

    #[test]
    fn drop_to_zero_steps_are_bounded_by_the_smoother() {
        let (shared, mut stage) = volume(1.0);
        shared.store(0.0_f32.to_bits(), Ordering::Relaxed);
        let coeff = 1.0 - (-1.0 / (0.010 * RATE as f32)).exp();
        let mut previous = 1.0_f32;
        let mut largest = 0.0_f32;
        for _ in 0..8 {
            let mut samples = vec![1.0_f32; 512];
            stage.apply(&mut samples);
            for gain in samples {
                assert!(gain <= previous, "gain rose during a drop");
                largest = largest.max(previous - gain);
                previous = gain;
            }
        }
        assert!(largest <= coeff + 1e-6, "step {largest} exceeds {coeff}");
        assert!(largest > coeff * 0.9, "smoother too slow: step {largest}");
    }

    #[test]
    fn non_finite_level_passes_at_unity() {
        let (_, mut stage) = volume(f32::NAN);
        let input = block(0);
        let mut samples = input.clone();
        stage.apply(&mut samples);
        assert_eq!(samples, input);
    }

    #[test]
    fn mute_ramps_to_silence_without_a_step_and_restores_the_level() {
        let level = Arc::new(AtomicU32::new(1.0_f32.to_bits()));
        let muted = Arc::new(AtomicBool::new(false));
        let mut stage = SoftwareVolume::new(
            Arc::clone(&level),
            Arc::clone(&muted),
            Arc::new(AtomicBool::new(false)),
            Arc::new(AtomicBool::new(false)),
        );
        stage.prepare(RATE);
        muted.store(true, Ordering::Relaxed);
        let coeff = 1.0 - (-1.0 / (0.010 * RATE as f32)).exp();
        let mut previous = 1.0_f32;
        for _ in 0..40 {
            let mut samples = vec![1.0_f32; 512];
            stage.apply(&mut samples);
            for gain in samples {
                assert!(previous - gain <= coeff + 1e-6, "mute clicked");
                previous = gain;
            }
        }
        assert_eq!(previous, 0.0);
        muted.store(false, Ordering::Relaxed);
        let mut samples = vec![1.0_f32; 16_384];
        stage.apply(&mut samples);
        assert_eq!(*samples.last().unwrap(), 1.0);
    }

    #[test]
    fn device_owned_controls_bypass_the_software_level_and_mute() {
        let level = Arc::new(AtomicU32::new(0.55_f32.to_bits()));
        let muted = Arc::new(AtomicBool::new(true));
        let hardware_volume = Arc::new(AtomicBool::new(true));
        let hardware_mute = Arc::new(AtomicBool::new(true));
        let mut stage = SoftwareVolume::new(
            Arc::clone(&level),
            Arc::clone(&muted),
            Arc::clone(&hardware_volume),
            Arc::clone(&hardware_mute),
        );
        // The device owns volume and mute: unity, whatever was saved.
        stage.prepare(RATE);
        let mut samples = vec![0.5_f32; 8];
        stage.apply(&mut samples);
        assert!(samples.iter().all(|sample| *sample == 0.5));

        // The device owns volume but not mute: the software mute applies.
        hardware_mute.store(false, Ordering::Relaxed);
        stage.prepare(RATE);
        let mut samples = vec![0.5_f32; 8];
        stage.apply(&mut samples);
        assert!(samples.iter().all(|sample| *sample == 0.0));

        // A software-only output: the saved level applies as level squared.
        muted.store(false, Ordering::Relaxed);
        hardware_volume.store(false, Ordering::Relaxed);
        stage.prepare(RATE);
        let mut samples = vec![1.0_f32; 8];
        stage.apply(&mut samples);
        assert!(samples.iter().all(|sample| (*sample - 0.3025).abs() < 1e-6));
    }
}
