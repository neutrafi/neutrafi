//! Platform-neutral live audio chain: Correction -> headroom -> tone -> software volume.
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
//! change) resets filter memory; the 10 ms headroom ramp is unaffected.

use crate::correction_commands::{CorrectionRuntime, TonePacket};
use nf_correction::{process_chain, ChainHeadroom, Consumer, CorrectionBank, CorrectionStage};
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
    gain: f32,
    coeff: f32,
}

impl SoftwareVolume {
    const TAU_SECONDS: f32 = 0.010;
    /// Below this distance the gain snaps to its target, so unity is reached exactly.
    const SNAP: f32 = 1.0e-6;

    pub fn new(level: Arc<AtomicU32>, muted: Arc<AtomicBool>) -> Self {
        Self {
            level,
            muted,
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

    /// Current level squared, clamped to `0..=1`. A non-finite level passes at unity.
    fn target(&self) -> f32 {
        if self.muted.load(Ordering::Relaxed) {
            return 0.0;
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

pub struct LiveChain {
    correction: CorrectionStage,
    correction_consumer: Consumer<CorrectionBank>,
    bypassed: Arc<AtomicBool>,
    tone_consumer: Consumer<TonePacket>,
    live_rate: Arc<AtomicU32>,
    tone: Box<EqEngine>,
    seen_seq: u64,
    headroom: ChainHeadroom,
    scratch: Vec<f32>,
    volume: SoftwareVolume,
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
            seen_seq: 0,
            headroom: runtime.headroom,
            scratch: Vec::new(),
            volume: SoftwareVolume::new(runtime.software_volume, runtime.software_muted),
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
        // Tell the control side the real rate so its next publish matches.
        self.live_rate.store(rate, Ordering::Release);
        self.adopt_published();
        self.correction
            .snap_headroom(self.headroom.active_db, self.headroom.bypass_db);
        self.volume.prepare(sample_rate);
        self.scratch = vec![0.0; max_frames.max(4096) * 2];
    }

    /// Adopt the newest correction bank and tone packet. Real-time safe.
    fn adopt_published(&mut self) {
        let bank = *self.correction_consumer.read();
        self.correction.set_bank_if_newer(bank);
        let packet = self.tone_consumer.read();
        // Only adopt a packet whose engine matches the running rate, and take
        // its headroom with it. A mismatched packet is skipped whole (seq not
        // advanced) so tone and headroom stay consistent and a later matching
        // packet is still adopted.
        if packet.seq != self.seen_seq {
            if let Some(new) = packet.engine.as_deref_mut() {
                if new.sample_rate() == self.tone.sample_rate() {
                    self.seen_seq = packet.seq;
                    self.headroom = packet.headroom;
                    new.adopt_state_from(&mut self.tone);
                    std::mem::swap(new, &mut *self.tone);
                }
            }
        }
    }

    /// Apps -> Correction (with per-branch headroom) -> tone -> software volume -> output.
    pub fn process(&mut self, input: &[f32], output: &mut [f32], frames: usize) {
        let count = frames * 2;
        if count > self.scratch.len() {
            output[..count].copy_from_slice(&input[..count]);
            self.volume.apply(&mut output[..count]);
            return;
        }
        self.scratch[..count].copy_from_slice(&input[..count]);
        self.adopt_published();
        let bypassed = self.bypassed.load(Ordering::Relaxed);
        let _ = process_chain(
            &mut self.correction,
            &mut self.tone,
            self.headroom,
            bypassed,
            &mut self.scratch[..count],
        );
        self.volume.apply(&mut self.scratch[..count]);
        output[..count].copy_from_slice(&self.scratch[..count]);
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
    }
}

#[cfg(test)]
mod software_volume_tests {
    use super::*;

    const RATE: f64 = 44_100.0;

    fn volume(level: f32) -> (Arc<AtomicU32>, SoftwareVolume) {
        let shared = Arc::new(AtomicU32::new(level.to_bits()));
        let mut stage = SoftwareVolume::new(Arc::clone(&shared), Arc::new(AtomicBool::new(false)));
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
        let mut stage = SoftwareVolume::new(Arc::clone(&level), Arc::clone(&muted));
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
}
