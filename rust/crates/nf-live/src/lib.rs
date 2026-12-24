//! Platform-neutral live audio chain:
//! route mode -> Correction -> headroom -> EQ -> Check -> route trim and
//! balance -> limiter -> software volume. The engine writes the result to the
//! route's channels ([`LiveChain::channels`]).
//!
//! The macOS `StereoProcessor` is a thin wrapper around [`LiveChain`], which
//! keeps the real-time logic testable without Core Audio.
//!
//! EQ hand-off: the control thread builds a complete `EqEngine` at the
//! session rate together with the headroom computed for it and publishes both
//! as one [`EqPacket`] through a lock-free triple buffer. At the top of each
//! block the audio thread adopts a new packet by swapping engine contents with
//! the packet's slot (pointer moves, no allocation, no lock) and takes the
//! headroom targets of both branches (active and bypass) from the same packet,
//! so EQ and headroom change in the same block. Each branch gain is applied
//! inside the correction stage before its bypass crossfade, so it fades with
//! its branch. The swapped-out engine stays in the slot and is dropped by the
//! control thread when it next writes; the audio thread never frees memory.
//!
//! Listening states: [`Dry`] decides what replaces the Correction and the EQ.
//! While Neutrafi is off that is the untouched input. A bypass plays the
//! input at the correction preamp and channel timing, without Correction and
//! without EQ. Compare takes out the correction only, inside the correction
//! stage, so the EQ is the same on both of its sides. The filters keep running
//! while they are silent, and each change crossfades linearly over 10 ms, so
//! coming back needs no warm-up and never clicks. The limiter ceiling of the
//! profile holds for On and Compare only, and moves with that crossfade.
//!
//! Clicks: every EQ change runs the old and new engines side by side through a
//! 10 ms linear crossfade, keeping the old engine's filter memory alive until
//! the fade ends. A band that barely changed starts from a copy of that memory
//! (`EqEngine::adopt_state_from`), so tweaking it has no start-up transient.
//!
//! Check: the temporary Check-tab override ([`CheckStage`]) runs after the
//! EQ and before the limiter, so the limiter still bounds any boost it
//! makes. While no override is active it is skipped entirely. Neither stage
//! clips: a peak past full scale reaches the limiter whole.
//!
//! Clip metering: a block whose pre-limiter signal reaches full scale while the
//! chain input stays at or below full scale bumps a shared counter (one
//! relaxed atomic add). App boosts above input full scale do not count. The tray
//! polls it and latches the Clip state on the control side.

use nf_correction::{ChainHeadroom, Consumer, CorrectionBank, CorrectionStage};
use nf_eq::EqEngine;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::Arc;

mod build;
pub use build::*;

mod params;
pub use params::*;

mod check_fit;
pub use check_fit::*;

mod dry;
use dry::Dry;

mod gain;
pub use gain::*;

mod handoff;
pub use handoff::{CheckPacket, CorrectionRuntime, EqPacket};

mod limiter;
pub use limiter::*;

mod route;
use route::RouteStage;
pub use route::{Route, RouteMode, SharedRoute, FRONT_PAIR, MAX_BALANCE, MAX_TRIM_DB, MIN_TRIM_DB};

/// EQ change crossfade length, matching the correction bypass ramp.
const EQ_CROSSFADE_MS: f32 = 10.0;
/// Length of the dry/wet crossfade when the process switch turns the chain on
/// or off.
const PROCESS_FADE_MS: f32 = 10.0;

/// What a chain plays between its input and the Check stage.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Listening {
    /// Correction and EQ.
    On,
    /// The EQ without the correction, for judging the correction alone.
    Compare,
    /// Neither, at the correction preamp and channel timing.
    Bypass,
    /// The untouched input.
    Off,
}

pub struct LiveChain {
    correction: CorrectionStage,
    correction_consumer: Consumer<CorrectionBank>,
    bypassed: Arc<AtomicBool>,
    /// While set, a bypass takes out the correction only and the EQ stays.
    compare: Arc<AtomicBool>,
    eq_consumer: Consumer<EqPacket>,
    live_rate: Arc<AtomicU32>,
    eq: Box<EqEngine>,
    /// The engine the last EQ change replaced. It fades out while
    /// `eq_mix < 1`, then stays parked until the next packet carries it back
    /// to the control thread, so the audio thread never frees an engine.
    eq_previous: Option<Box<EqEngine>>,
    eq_mix: f32,
    eq_fade_buffer: Vec<f32>,
    seen_seq: u64,
    headroom: ChainHeadroom,
    scratch: Vec<f32>,
    dry: Dry,
    check: CheckStage,
    route: RouteStage,
    limiter: TruePeakLimiter,
    /// Active profile limiter ceiling as f32 bits, read once per block.
    limiter_ceiling_dbfs: Arc<AtomicU32>,
    volume: SoftwareVolume,
    clip_blocks: Arc<AtomicU32>,
    /// What was published last is the sound of another output.
    new_output: Arc<AtomicBool>,
    /// False passes the input through unchanged. Shared with the publisher.
    process_enabled: Arc<AtomicBool>,
    /// Share of the chain in the output: 1.0 processed, 0.0 dry input.
    process_mix: f32,
    /// Change of `process_mix` per frame during a switch fade.
    process_step: f32,
}

/// True when any sample is at or past 0 dBFS, the level the output clips at.
pub fn reaches_full_scale(samples: &[f32]) -> bool {
    samples.iter().any(|sample| sample.abs() >= 1.0)
}

impl LiveChain {
    pub fn new(runtime: CorrectionRuntime) -> Self {
        let limiter = TruePeakLimiter::new(f64::from(runtime.stage.sample_rate()));
        let mut chain = Self {
            correction: runtime.stage,
            correction_consumer: runtime.consumer,
            bypassed: runtime.bypassed,
            compare: runtime.compare,
            eq_consumer: runtime.eq_consumer,
            live_rate: runtime.live_rate,
            eq: runtime.eq,
            eq_previous: None,
            eq_mix: 1.0,
            eq_fade_buffer: Vec::new(),
            seen_seq: 0,
            headroom: runtime.headroom,
            scratch: Vec::new(),
            dry: Dry::default(),
            check: CheckStage::new(runtime.check),
            route: RouteStage::new(runtime.route),
            limiter,
            limiter_ceiling_dbfs: runtime.limiter_ceiling_dbfs,
            volume: SoftwareVolume::new(
                runtime.software_volume,
                runtime.software_muted,
                runtime.hardware_volume,
                runtime.hardware_mute,
            ),
            clip_blocks: runtime.clip_blocks,
            new_output: runtime.new_output,
            process_enabled: Arc::new(AtomicBool::new(true)),
            process_mix: 1.0,
            process_step: 1.0,
        };
        chain
            .correction
            .snap_headroom(chain.headroom.active_db, chain.headroom.bypass_db);
        chain
    }

    /// Adopts the runtime's clip counter; a host with its own watcher reads it.
    pub fn clip_counter(&self) -> Arc<AtomicU32> {
        Arc::clone(&self.clip_blocks)
    }

    /// Run before the first callback (allocation is fine here).
    pub fn prepare(&mut self, sample_rate: f64, max_frames: usize) {
        let rate = sample_rate.round() as u32;
        // The control side builds at the probed session rate. If Core Audio
        // starts at another rate, rebuild locally so the EQ matches.
        if self.eq.sample_rate().round() as u32 != rate {
            if let Ok(engine) = self.eq.at_rate(rate) {
                *self.eq = engine;
            }
        }
        self.eq_previous = None;
        self.eq_mix = 1.0;
        let on = self.process_enabled.load(Ordering::Relaxed);
        self.process_mix = if on { 1.0 } else { 0.0 };
        self.process_step = 1.0 / (sample_rate as f32 * PROCESS_FADE_MS / 1_000.0).max(1.0);
        // Tell the control side the real rate so its next publish matches.
        self.live_rate.store(rate, Ordering::Release);
        self.adopt_published();
        self.correction
            .snap_headroom(self.headroom.active_db, self.headroom.bypass_db);
        self.check.prepare(rate);
        self.limiter.prepare(sample_rate);
        self.volume.prepare(sample_rate);
        self.scratch = vec![0.0; max_frames.max(4096) * 2];
        self.eq_fade_buffer = vec![0.0; self.scratch.len()];
        self.route.prepare(sample_rate, self.scratch.len(), on);
        self.dry.prepare(sample_rate, self.scratch.len());
        self.snap_listening();
    }

    /// Jump to the sound and the ceiling the listener asks for, without a fade.
    fn snap_listening(&mut self) {
        let listening = self.listening();
        self.dry.snap(listening);
        self.limiter.set_ceiling_dbfs(self.ceiling_dbfs(listening));
    }

    /// The ceiling of the profile belongs to the profile's sound. The original
    /// sound is held at the default, which only guards against overshoots.
    fn ceiling_dbfs(&self, listening: Listening) -> f32 {
        match listening {
            Listening::On | Listening::Compare => {
                f32::from_bits(self.limiter_ceiling_dbfs.load(Ordering::Relaxed))
            }
            Listening::Bypass | Listening::Off => DEFAULT_LIMITER_CEILING_DBFS,
        }
    }

    /// What the listener asks for right now. The compare flag is written
    /// before the bypass flag, so it is read after it.
    fn listening(&self) -> Listening {
        if !self.correction.bank().enabled() {
            Listening::Off
        } else if !self.bypassed.load(Ordering::Acquire) {
            Listening::On
        } else if self.compare.load(Ordering::Relaxed) {
            Listening::Compare
        } else {
            Listening::Bypass
        }
    }

    /// Adopt the newest correction bank and EQ packet. Real-time safe.
    fn adopt_published(&mut self) {
        let bank = *self.correction_consumer.read();
        self.correction.set_bank_if_newer(bank);
        // A packet that arrives during a fade waits in the triple buffer; the
        // newest one is adopted once the fade ends. Only adopt a packet whose
        // engine matches the running rate, and take its headroom with it. A
        // mismatched packet is skipped whole (seq not advanced) so EQ and
        // headroom stay consistent and a later matching packet is still adopted.
        if self.eq_mix < 1.0 {
            return;
        }
        let packet = self.eq_consumer.read();
        if packet.seq == self.seen_seq {
            return;
        }
        let Some(new) = packet.engine.as_ref() else {
            return;
        };
        if new.sample_rate() != self.eq.sample_rate() {
            return;
        }
        let Some(mut incoming) = packet.engine.take() else {
            return;
        };
        self.seen_seq = packet.seq;
        self.headroom = packet.headroom;
        // The emptied slot carries the parked engine back to the control
        // thread, which frees it.
        packet.engine = self.eq_previous.take();
        incoming.adopt_state_from(&self.eq);
        self.eq_previous = Some(std::mem::replace(&mut self.eq, incoming));
        self.eq_mix = 0.0;
    }

    /// Shared switch the publisher writes: false passes sound through unchanged.
    pub fn process_flag(&self) -> Arc<AtomicBool> {
        Arc::clone(&self.process_enabled)
    }

    /// Clear the filter and limiter memory and snap the headroom, so the chain
    /// restarts as a fresh one does. Real-time safe.
    fn reset_memory(&mut self) {
        self.correction.reset();
        self.eq.reset_state();
        self.eq_mix = 1.0;
        self.limiter.reset();
        self.check.reset();
        self.adopt_published();
        self.correction
            .snap_headroom(self.headroom.active_db, self.headroom.bypass_db);
        self.snap_listening();
    }

    /// Take the published sound at once, without a fade from the one before:
    /// that one belongs to an output this chain no longer plays on. Real-time
    /// safe.
    fn start_on_new_output(&mut self, on: bool) {
        self.route.snap(on);
        self.reset_memory();
        // The adoption above starts the fades of an ordinary change.
        self.eq_mix = 1.0;
        self.eq.reset_state();
        self.correction.reset();
    }

    /// The process switch: while on, the output is the chain; while off, the
    /// dry input. Each change crossfades linearly over `PROCESS_FADE_MS`. The
    /// chain is idle while fully dry, and turning it on clears its memory
    /// before the fade-in, so no stale state is heard. Real-time safe.
    ///
    /// The output is for [`LiveChain::channels`], read after this call. A dry
    /// input belongs to the front pair, so a switch that also changes the
    /// channels goes through silence.
    pub fn process(&mut self, input: &[f32], output: &mut [f32], frames: usize) {
        let count = frames * 2;
        let mut on = self.process_enabled.load(Ordering::Relaxed);
        if self.new_output.swap(false, Ordering::Acquire) {
            self.start_on_new_output(on);
        }
        if self.route.begin(on) {
            if on && self.process_mix == 0.0 {
                self.reset_memory();
            }
            self.process_mix = if on { 1.0 } else { 0.0 };
        } else if self.route.leaving() {
            on = self.process_mix > 0.0;
        }
        self.process_switched(on, &input[..count], &mut output[..count], frames);
        self.route.fade(&mut output[..count]);
    }

    /// The chain, the dry input, or the crossfade between them.
    fn process_switched(&mut self, on: bool, input: &[f32], output: &mut [f32], frames: usize) {
        if self.process_mix == 0.0 {
            if !on {
                output.copy_from_slice(input);
                return;
            }
            self.reset_memory();
        }
        self.process_wet(input, output, frames);
        let target = if on { 1.0 } else { 0.0 };
        let mut mix = self.process_mix;
        let (wet, _) = output.as_chunks_mut::<2>();
        let (dry, _) = input.as_chunks::<2>();
        for (wet, dry) in wet.iter_mut().zip(dry) {
            mix = gain::approach(mix, target, self.process_step);
            if mix <= 0.0 {
                *wet = *dry;
            } else if mix < 1.0 {
                for channel in 0..2 {
                    wet[channel] = dry[channel] + mix * (wet[channel] - dry[channel]);
                }
            }
        }
        self.process_mix = mix;
    }

    /// The device channels, counted from 0, that take left and right of the
    /// block `process` just made. Every other channel must stay silent.
    pub fn channels(&self) -> [u16; 2] {
        self.route.channels()
    }

    /// The gain of the software volume and mute, for an engine that lets the sound
    /// past the chain after a fault. Real-time safe.
    pub fn volume(&self) -> f32 {
        self.volume.target()
    }

    /// Level at the start and the end of the block for what an engine receives on
    /// the channels after the front pair. They pass on beside a front pair, as
    /// surround sound does, and are silent beside any other pair.
    pub fn others(&self) -> [f32; 2] {
        self.route.others()
    }

    /// Apps -> route mode -> Correction (with per-branch headroom) -> EQ, or the
    /// dry sound -> Check -> trim and balance -> limiter -> software volume ->
    /// output. An oversized scratch fails open, passing through the route, the
    /// limiter and software volume. Either way the output is metered for
    /// clipping.
    fn process_wet(&mut self, input: &[f32], output: &mut [f32], frames: usize) {
        let count = frames * 2;
        if count > self.scratch.len() {
            let ceiling_dbfs = self.ceiling_dbfs(self.listening());
            self.limiter.fade_ceiling_dbfs(ceiling_dbfs);
            let mut input_over = false;
            for (out, sample) in output[..count].iter_mut().zip(&input[..count]) {
                *out = *sample;
                if sample.abs() > 1.0 {
                    input_over = true;
                }
            }
            self.route.mix(&mut output[..count]);
            self.route.level(&mut output[..count]);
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
        let mixed = self.route.mix_and_keep(&mut self.scratch[..count]);
        self.adopt_published();
        let listening = self.listening();
        self.limiter.fade_ceiling_dbfs(self.ceiling_dbfs(listening));
        let _ = self.correction.process_interleaved_with_dry(
            &mut self.scratch[..count],
            self.dry.buffer(count),
            listening == Listening::Compare,
            self.headroom.active_db,
            self.headroom.bypass_db,
        );
        self.process_eq(count);
        let dry = if mixed {
            self.route.kept(count)
        } else {
            &input[..count]
        };
        self.dry.mix(dry, &mut self.scratch[..count], listening);
        self.check.process(&mut self.scratch[..count]);
        self.route.level(&mut self.scratch[..count]);
        let pre_limiter_full = reaches_full_scale(&self.scratch[..count]);
        self.limiter.process(&mut self.scratch[..count]);
        self.volume.apply(&mut self.scratch[..count]);
        output[..count].copy_from_slice(&self.scratch[..count]);
        self.meter_clip(pre_limiter_full && !input_over);
    }

    fn process_eq(&mut self, count: usize) {
        let step = 1.0 / (self.eq.sample_rate() * EQ_CROSSFADE_MS / 1_000.0).max(1.0);
        if self.eq_mix < 1.0 {
            if let Some(old) = self.eq_previous.as_deref_mut() {
                self.eq_fade_buffer[..count].copy_from_slice(&self.scratch[..count]);
                let _ = self
                    .eq
                    .process_interleaved_unclipped(&mut self.scratch[..count]);
                let _ = old.process_interleaved_unclipped(&mut self.eq_fade_buffer[..count]);
                let mut alpha = self.eq_mix;
                for (frame, old) in self.scratch[..count]
                    .chunks_mut(2)
                    .zip(self.eq_fade_buffer[..count].chunks(2))
                {
                    frame[0] = old[0] + alpha * (frame[0] - old[0]);
                    frame[1] = old[1] + alpha * (frame[1] - old[1]);
                    alpha = (alpha + step).min(1.0);
                }
                self.eq_mix = alpha;
            } else {
                self.eq_mix = 1.0;
                let _ = self
                    .eq
                    .process_interleaved_unclipped(&mut self.scratch[..count]);
            }
        } else {
            let _ = self
                .eq
                .process_interleaved_unclipped(&mut self.scratch[..count]);
        }
    }

    /// Total latency of the live chain: the active correction bank's latency
    /// while Neutrafi is on, plus the limiter lookahead.
    pub fn latency_samples(&self) -> usize {
        let bank = self.correction.bank();
        let correction = if bank.enabled() {
            bank.latency_samples()
        } else {
            0
        };
        correction + self.limiter.lookahead_samples()
    }

    /// Read-only views of the chain state. The desktop wiring tests check the
    /// control-side hand-off through these; the audio thread never uses them.
    pub fn correction(&self) -> &CorrectionStage {
        &self.correction
    }

    pub fn eq(&self) -> &EqEngine {
        self.eq.as_ref()
    }

    pub fn eq_mix(&self) -> f32 {
        self.eq_mix
    }

    /// True while the engine the last EQ change replaced is still parked.
    pub fn eq_parked(&self) -> bool {
        self.eq_previous.is_some()
    }

    pub fn headroom(&self) -> ChainHeadroom {
        self.headroom
    }

    pub fn seen_seq(&self) -> u64 {
        self.seen_seq
    }

    /// True when the chain only copies its input to the front pair: the process
    /// switch is off and its fade has ended, so a silent block needs no
    /// processing. Real-time safe.
    pub fn is_dry(&self) -> bool {
        self.process_mix == 0.0
            && self.route.at_front()
            && !self.process_enabled.load(Ordering::Relaxed)
    }

    pub fn scratch_len(&self) -> usize {
        self.scratch.len()
    }

    pub fn limiter_gain(&self) -> f32 {
        self.limiter.gain
    }

    pub fn check(&self) -> &CheckStage {
        &self.check
    }

    /// True while the EQ hand-off slot holds an engine for the control side
    /// to take back.
    pub fn handback_slot_holds_engine(&mut self) -> bool {
        self.eq_consumer.read().engine.is_some()
    }

    /// Count one overshooting block. Real-time safe: one relaxed atomic add.
    fn meter_clip(&self, hit: bool) {
        if hit {
            self.clip_blocks.fetch_add(1, Ordering::Relaxed);
        }
    }
}

#[cfg(test)]
mod test_alloc;

#[cfg(test)]
mod tests;
