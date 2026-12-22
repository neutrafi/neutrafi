//! The route: how the sound uses one output. It has four parts, at three
//! places of the chain.
//!
//! - The mode (stereo, swap, mono, one side) changes what is played, so it
//!   comes first: Correction belongs to a speaker, not to a side of the music.
//! - Trim and balance are level. They come after everything that can replace
//!   the sound, so Compare, a bypass and the main switch never change the
//!   level, and before the limiter, so a positive trim never clips.
//! - The channels are where the engine writes. The chain only says which.
//!
//! A new mode, trim or balance ramps. New channels fade the sound out, move
//! while it is silent, and fade it in again: nothing jumps on either pair. The
//! limiter still holds a moment of sound at the old level then, so the silence
//! lasts until that is gone.

use crate::db_to_gain;
use crate::gain::approach;
use crate::limiter::limiter_lookahead_samples;
use serde::{Deserialize, Serialize};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;

/// Ramp to a new trim or balance.
const LEVEL_RAMP_MS: f32 = 30.0;
/// Ramp to a new mode, and each half of the fade around a channel change.
const FADE_MS: f32 = 10.0;

pub const MIN_TRIM_DB: f32 = -24.0;
pub const MAX_TRIM_DB: f32 = 12.0;
/// Balance from `-MAX_BALANCE` (left only) to `MAX_BALANCE` (right only).
pub const MAX_BALANCE: i8 = 50;
/// The channels every output is used with unless a route names others.
pub const FRONT_PAIR: [u16; 2] = [0, 1];

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum RouteMode {
    #[default]
    Stereo,
    /// Left and right change places.
    Swap,
    /// Both sides play the same sum.
    Mono,
    /// Only the left side plays.
    Left,
    /// Only the right side plays.
    Right,
}

impl RouteMode {
    const ALL: [Self; 5] = [
        Self::Stereo,
        Self::Swap,
        Self::Mono,
        Self::Left,
        Self::Right,
    ];

    /// `out_l = m[0] l + m[1] r`, `out_r = m[2] l + m[3] r`. No row adds up to
    /// more than one, so no mode makes the sound louder than its input.
    fn matrix(self) -> [f32; 4] {
        match self {
            Self::Stereo => [1.0, 0.0, 0.0, 1.0],
            Self::Swap => [0.0, 1.0, 1.0, 0.0],
            Self::Mono => [0.5; 4],
            Self::Left => [1.0, 0.0, 0.0, 0.0],
            Self::Right => [0.0, 0.0, 0.0, 1.0],
        }
    }
}

/// How the sound uses one output. The default changes nothing.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Route {
    /// The device channels that carry left and right, counted from 0. Every
    /// other channel is silent.
    pub channels: [u16; 2],
    pub mode: RouteMode,
    /// Level of both sides in dB.
    pub trim_db: f32,
    /// Turns the other side down, see [`MAX_BALANCE`].
    pub balance: i8,
}

impl Default for Route {
    fn default() -> Self {
        Self {
            channels: FRONT_PAIR,
            mode: RouteMode::Stereo,
            trim_db: 0.0,
            balance: 0,
        }
    }
}

impl Route {
    /// True when the output sounds the same without Neutrafi.
    pub fn is_plain(self) -> bool {
        self.pack() == Self::default().pack()
    }

    /// Linear gain of left and right. A balance only turns one side down, in a
    /// straight line to silence at its end.
    pub fn gains(self) -> [f32; 2] {
        let trim = db_to_gain(self.trim_db);
        let balance = f32::from(self.balance) / f32::from(MAX_BALANCE);
        [
            trim * (1.0 - balance.max(0.0)),
            trim * (1.0 + balance.min(0.0)),
        ]
    }

    /// One word, so the audio thread never sees half of a change. The trim
    /// keeps two decimals. Any value out of range comes back inside it.
    fn pack(self) -> u64 {
        let trim = if self.trim_db.is_finite() {
            self.trim_db.clamp(MIN_TRIM_DB, MAX_TRIM_DB)
        } else {
            0.0
        };
        let trim = (trim * 100.0).round() as i16;
        let balance = self.balance.clamp(-MAX_BALANCE, MAX_BALANCE);
        u64::from(self.channels[0])
            | u64::from(self.channels[1]) << 16
            | u64::from(trim.cast_unsigned()) << 32
            | u64::from(balance.cast_unsigned()) << 48
            | (self.mode as u64) << 56
    }

    fn unpack(word: u64) -> Self {
        let mode = (word >> 56) as usize;
        Self {
            channels: [word as u16, (word >> 16) as u16],
            trim_db: f32::from(((word >> 32) as u16).cast_signed()) / 100.0,
            balance: ((word >> 48) as u8).cast_signed(),
            mode: RouteMode::ALL.get(mode).copied().unwrap_or_default(),
        }
    }
}

/// The route the control side asks for, read once per block.
#[derive(Debug)]
pub struct SharedRoute(AtomicU64);

impl Default for SharedRoute {
    fn default() -> Self {
        Self::new(Route::default())
    }
}

impl SharedRoute {
    pub fn new(route: Route) -> Self {
        Self(AtomicU64::new(route.pack()))
    }

    pub fn set(&self, route: Route) {
        self.0.store(route.pack(), Ordering::Release);
    }

    pub fn get(&self) -> Route {
        Route::unpack(self.0.load(Ordering::Acquire))
    }
}

/// Values that move to their targets in a straight line, all in the same time.
struct Ramp<const N: usize> {
    now: [f32; N],
    target: [f32; N],
    step: [f32; N],
    left: u32,
}

impl<const N: usize> Ramp<N> {
    fn new(values: [f32; N]) -> Self {
        Self {
            now: values,
            target: values,
            step: [0.0; N],
            left: 0,
        }
    }

    fn aim(&mut self, target: [f32; N], frames: u32) {
        if target == self.target {
            return;
        }
        let frames = frames.max(1);
        for ((step, target), now) in self.step.iter_mut().zip(target).zip(self.now) {
            *step = (target - now) / frames as f32;
        }
        self.target = target;
        self.left = frames;
    }

    fn next(&mut self) -> [f32; N] {
        if self.left > 1 {
            for (now, step) in self.now.iter_mut().zip(self.step) {
                *now += step;
            }
            self.left -= 1;
        } else {
            self.now = self.target;
            self.left = 0;
        }
        self.now
    }

    fn rests_at(&self, values: [f32; N]) -> bool {
        self.left == 0 && self.now == values
    }
}

/// The audio thread's side of a route. No allocation, lock or system call
/// after `prepare`.
pub(crate) struct RouteStage {
    shared: Arc<SharedRoute>,
    /// The channels the engine writes to.
    channels: [u16; 2],
    matrix: Ramp<4>,
    gains: Ramp<2>,
    /// Share of the sound at the output: below 1 only around a channel change.
    fade: f32,
    /// `fade` at the start of the block.
    faded_from: f32,
    fade_step: f32,
    /// Frames of silence left after a channel change.
    silent: u32,
    /// Sound the limiter holds back, in frames.
    lookahead: u32,
    /// The channels in use are no longer the ones asked for.
    leaving: bool,
    level_frames: u32,
    mode_frames: u32,
    /// The input of the block in the route's mode, unless that is stereo.
    mixed: Vec<f32>,
}

impl RouteStage {
    pub(crate) fn new(shared: Arc<SharedRoute>) -> Self {
        let mut stage = Self {
            shared,
            channels: FRONT_PAIR,
            matrix: Ramp::new(RouteMode::Stereo.matrix()),
            gains: Ramp::new([1.0; 2]),
            fade: 1.0,
            faded_from: 1.0,
            fade_step: 1.0,
            silent: 0,
            lookahead: 0,
            leaving: false,
            level_frames: 1,
            mode_frames: 1,
            mixed: Vec::new(),
        };
        stage.snap(true);
        stage
    }

    /// Run before the first callback (allocation is fine here).
    pub(crate) fn prepare(&mut self, sample_rate: f64, samples: usize, on: bool) {
        let frames = |ms: f32| (sample_rate as f32 * ms / 1_000.0).max(1.0);
        self.fade_step = 1.0 / frames(FADE_MS);
        self.mode_frames = frames(FADE_MS) as u32;
        self.level_frames = frames(LEVEL_RAMP_MS) as u32;
        self.lookahead = limiter_lookahead_samples(sample_rate) as u32;
        self.mixed = vec![0.0; samples];
        self.snap(on);
    }

    /// The route the chain must play: none while the process switch is off,
    /// because the sound then passes as it came.
    fn wanted(&self, on: bool) -> Route {
        if on {
            self.shared.get()
        } else {
            Route::default()
        }
    }

    /// Take the wanted route at once. Only while nothing is heard.
    pub(crate) fn snap(&mut self, on: bool) {
        let route = self.wanted(on);
        self.channels = route.channels;
        self.matrix = Ramp::new(route.mode.matrix());
        self.gains = Ramp::new(route.gains());
        self.fade = 1.0;
        self.silent = 0;
        self.leaving = false;
    }

    /// Call first in each block. True when the sound moved to other channels
    /// just now, at silence: what plays may then change without a fade.
    pub(crate) fn begin(&mut self, on: bool) -> bool {
        let route = self.wanted(on);
        self.leaving = route.channels != self.channels;
        // The sound leaves as it is; the rest of the route goes with it.
        if self.leaving && self.fade > 0.0 {
            return false;
        }
        // The speaker delay may still hold the old mode, so that never jumps.
        self.matrix.aim(route.mode.matrix(), self.mode_frames);
        if self.leaving {
            self.channels = route.channels;
            self.gains = Ramp::new(route.gains());
            self.silent = self.lookahead;
            self.leaving = false;
            return true;
        }
        self.gains.aim(route.gains(), self.level_frames);
        false
    }

    /// The sound still fades out on channels it must leave.
    pub(crate) fn leaving(&self) -> bool {
        self.leaving
    }

    /// True when the front pair plays at full level, as without a route.
    pub(crate) fn at_front(&self) -> bool {
        self.channels == FRONT_PAIR && self.fade == 1.0
    }

    pub(crate) fn channels(&self) -> [u16; 2] {
        self.channels
    }

    /// The level of the channels outside the front pair at the start and the end
    /// of the block, see [`crate::LiveChain::others`].
    pub(crate) fn others(&self) -> [f32; 2] {
        if self.channels == FRONT_PAIR {
            [self.faded_from, self.fade]
        } else {
            [0.0; 2]
        }
    }

    fn straight(&self) -> bool {
        self.matrix.rests_at(RouteMode::Stereo.matrix())
    }

    /// Bring `samples` into the mode of the route.
    pub(crate) fn mix(&mut self, samples: &mut [f32]) {
        if self.straight() {
            return;
        }
        for frame in samples.as_chunks_mut::<2>().0 {
            let m = self.matrix.next();
            let [left, right] = *frame;
            *frame = [m[0] * left + m[1] * right, m[2] * left + m[3] * right];
        }
    }

    /// Like [`RouteStage::mix`], and keep a copy for the sound without
    /// Correction and EQ. False when `samples` stay as they came.
    pub(crate) fn mix_and_keep(&mut self, samples: &mut [f32]) -> bool {
        if self.straight() {
            return false;
        }
        self.mix(samples);
        self.mixed[..samples.len()].copy_from_slice(samples);
        true
    }

    /// The copy of the last `mix_and_keep`.
    pub(crate) fn kept(&self, count: usize) -> &[f32] {
        &self.mixed[..count]
    }

    /// Apply trim and balance.
    pub(crate) fn level(&mut self, samples: &mut [f32]) {
        if self.gains.rests_at([1.0; 2]) {
            return;
        }
        for frame in samples.as_chunks_mut::<2>().0 {
            let gains = self.gains.next();
            frame[0] *= gains[0];
            frame[1] *= gains[1];
        }
    }

    /// The fade around a channel change, on the finished sound.
    pub(crate) fn fade(&mut self, output: &mut [f32]) {
        self.faded_from = self.fade;
        let target = if self.leaving { 0.0 } else { 1.0 };
        if self.fade == target {
            return;
        }
        for frame in output.as_chunks_mut::<2>().0 {
            if self.silent > 0 {
                self.silent -= 1;
            } else {
                self.fade = approach(self.fade, target, self.fade_step);
            }
            frame[0] *= self.fade;
            frame[1] *= self.fade;
        }
    }
}
