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

/// Stereo-linked peak limiter with an instant attack and 100 ms release.
const LIMITER_CEILING: f32 = 0.999;

fn limit_samples(gain: &mut f32, release: f32, samples: &mut [f32]) {
    for frame in samples.as_chunks_mut::<2>().0 {
        let left = if frame[0].is_finite() { frame[0] } else { 0.0 };
        let right = if frame[1].is_finite() { frame[1] } else { 0.0 };
        let peak = left.abs().max(right.abs());
        let wanted = if peak > 1.0 {
            LIMITER_CEILING / peak
        } else {
            1.0
        };
        let step = (1.0 - *gain) * release;
        let next = *gain + step;
        // f32 rounding stalls the release a few ULP below 1.0; snap once it stops moving.
        *gain = if step > 0.0 && next == *gain {
            1.0
        } else {
            next
        };
        if *gain > 0.99999 {
            *gain = 1.0;
        }
        *gain = (*gain).min(wanted);
        frame[0] = safety_clip(left * *gain);
        frame[1] = safety_clip(right * *gain);
    }
}

/// Tone layout crossfade length, matching the correction bypass ramp.
const TONE_CROSSFADE_MS: f32 = 10.0;

fn put_tone_retired(engine: Box<EqEngine>, retired: &mut [Option<Box<EqEngine>>; 4]) {
    if let Some(slot) = retired.iter_mut().find(|slot| slot.is_none()) {
        *slot = Some(engine);
    }
}

fn put_tone_box(
    engine: Box<EqEngine>,
    retired: &mut [Option<Box<EqEngine>>; 4],
    slot: &mut Option<Box<EqEngine>>,
) {
    if slot.is_none() {
        *slot = Some(engine);
    } else {
        put_tone_retired(engine, retired);
    }
}

fn drain_tone_retired(retired: &mut [Option<Box<EqEngine>>; 4], slot: &mut Option<Box<EqEngine>>) {
    if slot.is_none() {
        if let Some(engine) = retired.iter_mut().find_map(Option::take) {
            *slot = Some(engine);
        }
    }
}

pub struct LiveChain {
    correction: CorrectionStage,
    correction_consumer: Consumer<CorrectionBank>,
    bypassed: Arc<AtomicBool>,
    tone_consumer: Consumer<TonePacket>,
    live_rate: Arc<AtomicU32>,
    tone: Box<EqEngine>,
    tone_previous: Option<Box<EqEngine>>,
    tone_pending: Option<(Box<EqEngine>, ChainHeadroom)>,
    /// Retired engines wait here until a tone packet slot can carry them back
    /// to the control thread for dropping; the audio thread never frees.
    tone_retired: [Option<Box<EqEngine>>; 4],
    tone_mix: f32,
    tone_fade_buffer: Vec<f32>,
    seen_seq: u64,
    headroom: ChainHeadroom,
    scratch: Vec<f32>,
    check: CheckStage,
    limiter_gain: f32,
    limiter_release: f32,
    volume: SoftwareVolume,
    clip_blocks: Arc<AtomicU32>,
}

/// True when any sample is at or past 0 dBFS, the level the output clips at.
fn reaches_full_scale(samples: &[f32]) -> bool {
    samples.iter().any(|sample| sample.abs() >= 1.0)
}

impl LiveChain {
    pub fn new(runtime: CorrectionRuntime) -> Self {
        let mut chain = Self {
            correction: runtime.stage,
            correction_consumer: runtime.consumer,
            bypassed: runtime.bypassed,
            tone_consumer: runtime.tone_consumer,
            live_rate: runtime.live_rate,
            tone: runtime.tone,
            tone_previous: None,
            tone_pending: None,
            tone_retired: core::array::from_fn(|_| None),
            tone_mix: 1.0,
            tone_fade_buffer: Vec::new(),
            seen_seq: 0,
            headroom: runtime.headroom,
            scratch: Vec::new(),
            check: CheckStage::new(runtime.check),
            limiter_gain: 1.0,
            limiter_release: 0.0,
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
        self.tone_pending = None;
        self.tone_retired = core::array::from_fn(|_| None);
        self.tone_mix = 1.0;
        // Tell the control side the real rate so its next publish matches.
        self.live_rate.store(rate, Ordering::Release);
        self.adopt_published();
        self.correction
            .snap_headroom(self.headroom.active_db, self.headroom.bypass_db);
        self.check.prepare(rate);
        self.limiter_release = if sample_rate.is_finite() && sample_rate > 0.0 {
            1.0 - (-1.0 / (0.1 * sample_rate as f32)).exp()
        } else {
            0.0
        };
        self.limiter_gain = 1.0;
        self.volume.prepare(sample_rate);
        self.scratch = vec![0.0; max_frames.max(4096) * 2];
        self.tone_fade_buffer = vec![0.0; self.scratch.len()];
    }

    /// Adopt the newest correction bank and tone packet. Real-time safe.
    fn adopt_published(&mut self) {
        let bank = *self.correction_consumer.read();
        self.correction.set_bank_if_newer(bank);
        // Only adopt a packet whose engine matches the running rate, and take
        // its headroom with it. A mismatched packet is skipped whole (seq not
        // advanced) so tone and headroom stay consistent and a later matching
        // packet is still adopted.
        let mut adopted = None;
        {
            let packet = self.tone_consumer.read();
            if packet.seq != self.seen_seq {
                if let Some(new) = packet.engine.as_ref() {
                    if new.sample_rate() == self.tone.sample_rate() {
                        self.seen_seq = packet.seq;
                        let headroom = packet.headroom;
                        let incoming = packet.engine.take().expect("engine checked above");
                        adopted = Some((incoming, headroom));
                    }
                }
            }
        }
        if let Some((incoming, headroom)) = adopted {
            self.accept_tone(incoming, headroom);
        }
        let packet = self.tone_consumer.read();
        drain_tone_retired(&mut self.tone_retired, &mut packet.engine);
    }

    fn accept_tone(&mut self, mut incoming: Box<EqEngine>, headroom: ChainHeadroom) {
        if self.tone_mix < 1.0 {
            // Keep only the newest pending engine while the current fade runs.
            if let Some((replaced, _)) = self.tone_pending.replace((incoming, headroom)) {
                put_tone_retired(replaced, &mut self.tone_retired);
            }
            return;
        }
        self.headroom = headroom;
        if incoming.adopt_state_from(&mut self.tone) {
            let old = std::mem::replace(&mut self.tone, incoming);
            put_tone_retired(old, &mut self.tone_retired);
            return;
        }
        let old = std::mem::replace(&mut self.tone, incoming);
        self.tone_previous = Some(old);
        self.tone_mix = 0.0;
    }

    /// Apps -> Correction (with per-branch headroom) -> tone -> Check ->
    /// limiter -> software volume -> output. An oversized scratch fails open,
    /// passing through the limiter and software volume. Either way the output
    /// is metered for clipping.
    pub fn process(&mut self, input: &[f32], output: &mut [f32], frames: usize) {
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
            limit_samples(
                &mut self.limiter_gain,
                self.limiter_release,
                &mut output[..count],
            );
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
        limit_samples(
            &mut self.limiter_gain,
            self.limiter_release,
            &mut self.scratch[..count],
        );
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
        if self.tone_mix >= 1.0 && self.tone_previous.is_some() {
            if let Some(old) = self.tone_previous.take() {
                let packet = self.tone_consumer.read();
                put_tone_box(old, &mut self.tone_retired, &mut packet.engine);
            }
            if let Some((engine, headroom)) = self.tone_pending.take() {
                let old = std::mem::replace(&mut self.tone, engine);
                self.tone_previous = Some(old);
                self.tone_mix = 0.0;
                self.headroom = headroom;
            }
        }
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
    use nf_eq::{Channel, FilterKind, GlobalEq, ParametricBand};
    use std::alloc::{GlobalAlloc, Layout, System};
    use std::cell::Cell;

    /// Counts allocator calls made by the current thread while armed.
    struct CountingAlloc;

    thread_local! {
        static ARMED: Cell<bool> = const { Cell::new(false) };
        static COUNT: Cell<usize> = const { Cell::new(0) };
    }

    fn note() {
        let _ = ARMED.try_with(|armed| {
            if armed.get() {
                let _ = COUNT.try_with(|count| count.set(count.get() + 1));
            }
        });
    }

    // SAFETY: forwards to the system allocator unchanged.
    unsafe impl GlobalAlloc for CountingAlloc {
        unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
            note();
            unsafe { System.alloc(layout) }
        }
        unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
            note();
            unsafe { System.dealloc(ptr, layout) }
        }
        unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, new_size: usize) -> *mut u8 {
            note();
            unsafe { System.realloc(ptr, layout, new_size) }
        }
    }

    #[global_allocator]
    static ALLOCATOR: CountingAlloc = CountingAlloc;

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
            COUNT.with(|c| c.set(0));
            ARMED.with(|a| a.set(true));
            chain.process(&input, &mut output, 512);
            ARMED.with(|a| a.set(false));
            assert_eq!(COUNT.with(Cell::get), 0, "allocation in update {i}");
        }

        let loud = vec![2.0_f32; 1024];
        COUNT.with(|c| c.set(0));
        ARMED.with(|a| a.set(true));
        chain.process(&loud, &mut output, 512);
        ARMED.with(|a| a.set(false));
        assert_eq!(COUNT.with(Cell::get), 0, "allocation in limited block");
    }

    #[test]
    fn limiter_is_bit_identical_inside_full_scale() {
        let mut input = Vec::new();
        for frame in 0..256 {
            let left = (frame as f32 * 0.01).sin() * 0.9;
            let right = (frame as f32 * 0.02).cos() * 0.9;
            input.extend_from_slice(&[left, right]);
        }
        let mut output = input.clone();
        let mut gain = 1.0;
        limit_samples(&mut gain, 0.0, &mut output);
        assert_eq!(output, input);
        assert_eq!(gain, 1.0);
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
        let release = 1.0 - (-1.0 / (0.1 * RATE)).exp();
        let mut limited = signal.clone();
        let mut gain = 1.0;
        limit_samples(&mut gain, release, &mut limited);
        assert!(limited.iter().all(|sample| sample.abs() <= 1.0));

        let clipped: Vec<f32> = signal
            .iter()
            .map(|sample| sample.clamp(-1.0, 1.0))
            .collect();
        let start = (RATE * 0.05) as usize;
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
        assert!(limited_thd < 0.05, "limited THD {limited_thd}");
        assert!(
            clipped_thd > 0.2,
            "hard clip THD {clipped_thd} proves the difference"
        );
    }

    #[test]
    fn limiter_uses_the_same_gain_for_both_channels() {
        let release = 1.0 - (-1.0 / (0.1 * 48_000.0_f32)).exp();
        let mut input = Vec::new();
        for _ in 0..128 {
            input.extend_from_slice(&[2.0_f32, 0.5_f32]);
        }
        let mut output = input.clone();
        let mut gain = 1.0;
        limit_samples(&mut gain, release, &mut output);
        for frame in output.as_chunks::<2>().0 {
            assert!((frame[0] - frame[1] * 4.0).abs() < 1e-5);
            assert!(frame[0].abs() <= 1.0 && frame[1].abs() <= 1.0);
        }
    }

    #[test]
    fn limiter_releases_to_unity_after_a_burst() {
        let release = 1.0 - (-1.0 / (0.1 * 48_000.0_f32)).exp();
        let mut gain = 1.0;
        let mut burst = vec![1.2_f32; 480];
        limit_samples(&mut gain, release, &mut burst);
        assert!(gain < 1.0, "burst gain {gain}");
        let mut silence = vec![0.0_f32; 48_000 * 2];
        limit_samples(&mut gain, release, &mut silence);
        assert_eq!(gain, 1.0);
    }

    #[test]
    fn limiter_turns_non_finite_samples_into_silence() {
        let mut input = vec![
            f32::NAN,
            f32::INFINITY,
            f32::NEG_INFINITY,
            f32::NAN,
            f32::INFINITY,
            -f32::INFINITY,
        ];
        let mut gain = 1.0;
        limit_samples(&mut gain, 0.0, &mut input);
        assert_eq!(input, vec![0.0; 6]);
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
        COUNT.with(|c| c.set(0));
        ARMED.with(|a| a.set(true));
        chain.process(&loud, &mut output, 512);
        ARMED.with(|a| a.set(false));
        assert_eq!(COUNT.with(Cell::get), 0);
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
        // The correction stage's windowed-sinc alignment adds fixed bulk
        // latency, so the first samples are still in the delay line.
        let latency = nf_correction::FRACTIONAL_DELAY_LATENCY_SAMPLES * 2;
        assert!(output[latency..].iter().all(|sample| *sample == 1.0));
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
            let latency = nf_correction::FRACTIONAL_DELAY_LATENCY_SAMPLES as i64;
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
            let out = run(&mut chain, 4, |_| 0.9, |_| -0.9);
            assert!(out.chunks(2).all(|f| f[0] == 1.0 && f[1] == -1.0));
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
            for (i, settings) in changes.into_iter().enumerate() {
                check(&mut control, settings);
                COUNT.with(|c| c.set(0));
                ARMED.with(|a| a.set(true));
                // Enough blocks to fade out, swap and fade in.
                for _ in 0..8 {
                    chain.process(&input, &mut output, 512);
                }
                ARMED.with(|a| a.set(false));
                assert_eq!(COUNT.with(Cell::get), 0, "allocation in change {i}");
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
