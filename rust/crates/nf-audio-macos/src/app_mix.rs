//! Per-application tap mixing: the pure, realtime half.
//!
//! Every app with its own level has a private stereo tap in the live
//! aggregate and is excluded from the main tap, so the callback rebuilds the
//! mix as `main + sum(app * gain)`. App gains run from 0 to 2.0 and are
//! smoothed per sample; the ducking gain stays bounded to unity. Auto-ducking
//! lowers the main mix and every
//! non-talk app while a talk app is above the detection threshold.
//!
//! The control side publishes the tap layout once per pipeline, before the
//! first callback, through [`AppMixShared`]; levels, mute and ducking are
//! live atomic publications that never rebuild the session.

use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};

/// Upper bound on private app taps in one aggregate.
pub const MAX_APP_TAPS: usize = 64;
/// The summed taps stay bounded; the DSP chain is the ceiling for the mix.
const MAX_MIX_MAGNITUDE: f32 = 4.0;
/// Peak above which a talk app counts as speaking (about -34 dBFS).
pub const TALK_THRESHOLD: f32 = 0.02;
const GAIN_TAU_SECONDS: f32 = 0.010;
const DUCK_ATTACK_SECONDS: f32 = 0.040;
const DUCK_RELEASE_SECONDS: f32 = 0.400;
/// Keeps the duck engaged across the short gaps between words.
const DUCK_HOLD_SECONDS: f32 = 0.300;
const SNAP: f32 = 1.0e-6;

const UNPUBLISHED: u32 = 0;
const PUBLISHING: u32 = 1;
const PUBLISHED: u32 = 2;

/// Gain up to +6 dB for an app; NaN and negatives are silence, 2.0 is the ceiling.
pub fn clamp_app_gain(gain: f32) -> f32 {
    if gain.is_nan() {
        0.0
    } else {
        gain.clamp(0.0, 2.0)
    }
}

/// Ducking gain: NaN and negatives are silence, unity is the ceiling.
pub fn clamp_gain(gain: f32) -> f32 {
    if gain.is_nan() {
        0.0
    } else {
        gain.clamp(0.0, 1.0)
    }
}

/// One aggregate input stream as the HAL reports it.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct InputStream {
    pub channels: u32,
    /// Non-zero for native-endian 32-bit float linear PCM.
    pub float32: u32,
    pub sample_rate: f64,
}

/// Channel offsets of `taps` stereo taps (main first) in the aggregate input.
///
/// The output device contributes `device_streams` input streams first, in the
/// aggregate's own order; the taps are the trailing `taps` streams in tap-list
/// order. The count must match exactly so a device stream that looks like a
/// tap (a loopback device's stereo float input, for example) is not mistaken
/// for an application.
///
/// Core Audio sample-rate-converts tap streams to the aggregate's rate before
/// calling the IOProc: on this Mac a 48 kHz tap inside a 96 kHz aggregate
/// delivered 512-frame callbacks every 5.33 ms with the source EQ unchanged.
/// The aggregate callback rate is therefore authoritative, while the taps must
/// agree with each other on their reported native format.
pub fn tap_input_offsets(
    streams: &[InputStream],
    device_streams: usize,
    taps: usize,
    sample_rate: f64,
) -> Option<Vec<u32>> {
    if taps == 0 || !sample_rate.is_finite() || sample_rate <= 0.0 {
        return None;
    }
    if streams.len() != device_streams.checked_add(taps)? {
        return None;
    }
    let looks_like_tap = |stream: &InputStream| {
        stream.channels == 2
            && stream.float32 != 0
            && stream.sample_rate.is_finite()
            && stream.sample_rate > 0.0
    };
    let split = device_streams;
    let tap_streams = &streams[split..];
    if !tap_streams.iter().all(looks_like_tap) {
        return None;
    }
    let tap_rate = tap_streams[0].sample_rate;
    if tap_streams
        .iter()
        .any(|stream| (stream.sample_rate - tap_rate).abs() >= 0.5)
    {
        return None;
    }
    let mut offset = 0_u32;
    let mut offsets = Vec::with_capacity(taps);
    for (index, stream) in streams.iter().enumerate() {
        if index >= split {
            offsets.push(offset);
        }
        offset = offset.checked_add(stream.channels)?;
    }
    Some(offsets)
}

/// Reject a zero or oversized app count, a pair outside the input frame, and
/// any pair that overlaps another pair or the main tap.
pub fn validate_layout(main: u32, apps: &[u32], total_channels: u32) -> Result<(), String> {
    if apps.is_empty() || apps.len() > MAX_APP_TAPS {
        return Err(format!(
            "app tap count must be between 1 and {MAX_APP_TAPS}"
        ));
    }
    let in_range = |offset: u32| {
        offset
            .checked_add(2)
            .is_some_and(|end| end <= total_channels)
    };
    if !in_range(main) || !apps.iter().all(|&offset| in_range(offset)) {
        return Err("app tap offset is outside the aggregate input".to_string());
    }
    // In range, so offset + 2 cannot overflow.
    let overlaps = |a: u32, b: u32| a < b + 2 && b < a + 2;
    for (index, &offset) in apps.iter().enumerate() {
        if overlaps(offset, main) || apps[..index].iter().any(|&other| overlaps(offset, other)) {
            return Err("app tap pairs overlap".to_string());
        }
    }
    Ok(())
}

/// Control-to-callback publication. Layout fields are written only while no
/// IOProc runs; gains, talk flags and ducking are live.
pub struct AppMixShared {
    state: AtomicU32,
    started: AtomicBool,
    generation: AtomicU32,
    sample_rate: AtomicU32,
    main: AtomicU32,
    count: AtomicU32,
    offsets: [AtomicU32; MAX_APP_TAPS],
    gains: [AtomicU32; MAX_APP_TAPS],
    talk: [AtomicBool; MAX_APP_TAPS],
    /// Absolute sample peak per app slot since the last poll; 0 before any.
    peaks: [AtomicU32; MAX_APP_TAPS],
    ducking: AtomicBool,
    duck_gain: AtomicU32,
}

impl Default for AppMixShared {
    fn default() -> Self {
        Self::new()
    }
}

impl AppMixShared {
    pub const fn new() -> Self {
        Self {
            state: AtomicU32::new(UNPUBLISHED),
            started: AtomicBool::new(false),
            generation: AtomicU32::new(0),
            sample_rate: AtomicU32::new(0),
            main: AtomicU32::new(0),
            count: AtomicU32::new(0),
            offsets: [const { AtomicU32::new(0) }; MAX_APP_TAPS],
            gains: [const { AtomicU32::new(0x3f80_0000) }; MAX_APP_TAPS],
            talk: [const { AtomicBool::new(false) }; MAX_APP_TAPS],
            peaks: [const { AtomicU32::new(0) }; MAX_APP_TAPS],
            ducking: AtomicBool::new(false),
            duck_gain: AtomicU32::new(0x3f80_0000),
        }
    }

    /// Publish the tap layout for a new pipeline. Allowed once, before the
    /// first callback; [`Self::unpublish`] re-arms it after teardown.
    pub fn publish(
        &self,
        main: u32,
        apps: &[u32],
        total_channels: u32,
        sample_rate: f64,
    ) -> Result<(), String> {
        if self.started.load(Ordering::Acquire) {
            return Err("app tap layout is fixed once the callback has started".to_string());
        }
        if self
            .state
            .compare_exchange(UNPUBLISHED, PUBLISHING, Ordering::AcqRel, Ordering::Acquire)
            .is_err()
        {
            return Err("app tap layout is already published".to_string());
        }
        if let Err(error) = validate_layout(main, apps, total_channels) {
            self.state.store(UNPUBLISHED, Ordering::Release);
            return Err(error);
        }
        for (slot, &offset) in self.offsets.iter().zip(apps) {
            slot.store(offset, Ordering::Relaxed);
        }
        self.main.store(main, Ordering::Relaxed);
        self.count.store(apps.len() as u32, Ordering::Relaxed);
        self.sample_rate
            .store((sample_rate as f32).to_bits(), Ordering::Relaxed);
        self.generation.fetch_add(1, Ordering::Relaxed);
        self.state.store(PUBLISHED, Ordering::Release);
        Ok(())
    }

    /// The pipeline was torn down: no callback reads the layout any more.
    pub fn unpublish(&self) {
        self.state.store(UNPUBLISHED, Ordering::Release);
        self.started.store(false, Ordering::Release);
    }

    pub fn is_published(&self) -> bool {
        self.state.load(Ordering::Acquire) == PUBLISHED
    }

    /// Live per-app gain. A mute publishes silence; the stored level survives.
    pub fn set_slot(&self, index: usize, gain: f32, muted: bool, talk: bool) {
        if index >= MAX_APP_TAPS {
            return;
        }
        let gain = if muted { 0.0 } else { clamp_app_gain(gain) };
        self.gains[index].store(gain.to_bits(), Ordering::Relaxed);
        self.talk[index].store(talk, Ordering::Relaxed);
    }

    /// Control-side read: take the peak since the last poll for one slot.
    /// Atomic swap only; the callback only uses fetch_max.
    pub fn take_peak(&self, index: usize) -> f32 {
        if index >= MAX_APP_TAPS {
            return 0.0;
        }
        f32::from_bits(self.peaks[index].swap(0, Ordering::Relaxed))
    }

    /// Number of app slots in the published layout; control side only.
    pub(crate) fn slot_count(&self) -> usize {
        (self.count.load(Ordering::Relaxed) as usize).min(MAX_APP_TAPS)
    }

    pub fn set_ducking(&self, enabled: bool, duck_gain: f32) {
        self.duck_gain
            .store(clamp_gain(duck_gain).to_bits(), Ordering::Relaxed);
        self.ducking.store(enabled, Ordering::Relaxed);
    }
}

/// One input channel inside an interleaved buffer.
#[derive(Clone, Copy)]
pub struct Channel<'a> {
    data: &'a [f32],
    stride: usize,
    index: usize,
}

impl<'a> Channel<'a> {
    pub const SILENT: Channel<'static> = Channel {
        data: &[],
        stride: 1,
        index: 0,
    };

    pub fn new(data: &'a [f32], stride: usize, index: usize) -> Self {
        if stride == 0 || index >= stride {
            return Channel::SILENT;
        }
        Self {
            data,
            stride,
            index,
        }
    }

    pub fn frames(&self) -> usize {
        self.data.len() / self.stride
    }

    fn sample(&self, frame: usize) -> f32 {
        let value = self
            .data
            .get(frame * self.stride + self.index)
            .copied()
            .unwrap_or(0.0);
        if value.is_finite() {
            value
        } else {
            0.0
        }
    }
}

/// Core Audio `AudioBuffer`.
#[repr(C)]
pub struct AudioBuffer {
    pub channels: u32,
    pub bytes: u32,
    pub data: *mut f32,
}

/// Core Audio `AudioBufferList` header; `buffers` continues past index 0.
#[repr(C)]
pub struct AudioBufferList {
    pub count: u32,
    pub buffers: [AudioBuffer; 1],
}

/// Resolve an absolute input channel (counted across every buffer) to the
/// buffer that carries it.
///
/// # Safety
/// `list` must be null or point to a valid `AudioBufferList` whose buffers
/// stay alive for `'a`.
pub unsafe fn channel_at<'a>(list: *const AudioBufferList, channel: u32) -> Channel<'a> {
    if list.is_null() {
        return Channel::SILENT;
    }
    // SAFETY: `list` is non-null and valid for `'a`, per the caller contract.
    unsafe {
        let count = (*list).count as usize;
        let buffers = std::ptr::addr_of!((*list).buffers).cast::<AudioBuffer>();
        let mut base = 0_u32;
        for index in 0..count {
            let buffer = &*buffers.add(index);
            let next = base.saturating_add(buffer.channels);
            if channel < next {
                if buffer.data.is_null() {
                    return Channel::SILENT;
                }
                let samples = buffer.bytes as usize / std::mem::size_of::<f32>();
                let data = std::slice::from_raw_parts(buffer.data as *const f32, samples);
                return Channel::new(data, buffer.channels as usize, (channel - base) as usize);
            }
            base = next;
        }
        Channel::SILENT
    }
}

/// Realtime state owned by the callback: smoothed gains and the duck envelope.
pub struct AppMixer {
    generation: u32,
    gains: [f32; MAX_APP_TAPS],
    duck: f32,
    hold: u32,
    gain_k: f32,
    attack_k: f32,
    release_k: f32,
    hold_frames: u32,
}

impl Default for AppMixer {
    fn default() -> Self {
        Self::new()
    }
}

impl AppMixer {
    pub const fn new() -> Self {
        Self {
            generation: 0,
            gains: [1.0; MAX_APP_TAPS],
            duck: 1.0,
            hold: 0,
            gain_k: 1.0,
            attack_k: 1.0,
            release_k: 1.0,
            hold_frames: 0,
        }
    }

    /// Current duck multiplier, 1.0 when nothing is ducked.
    pub fn duck(&self) -> f32 {
        self.duck
    }

    /// A newly published layout starts every slot at its target (the slots may
    /// now belong to other apps) and recomputes the time constants.
    fn sync(&mut self, shared: &AppMixShared) {
        let generation = shared.generation.load(Ordering::Relaxed);
        if generation == self.generation {
            return;
        }
        self.generation = generation;
        let rate = f32::from_bits(shared.sample_rate.load(Ordering::Relaxed));
        let rate = if rate.is_finite() && rate > 0.0 {
            rate
        } else {
            48_000.0
        };
        let coefficient = |tau: f32| 1.0 - (-1.0 / (tau * rate)).exp();
        self.gain_k = coefficient(GAIN_TAU_SECONDS);
        self.attack_k = coefficient(DUCK_ATTACK_SECONDS);
        self.release_k = coefficient(DUCK_RELEASE_SECONDS);
        self.hold_frames = (DUCK_HOLD_SECONDS * rate) as u32;
        for (gain, target) in self.gains.iter_mut().zip(&shared.gains) {
            *gain = f32::from_bits(target.load(Ordering::Relaxed));
        }
        self.duck = 1.0;
        self.hold = 0;
    }

    /// Mix the main pair and `apps` into interleaved stereo `out`.
    /// No allocation, locks or panics: safe on the IOProc thread.
    pub fn mix(
        &mut self,
        shared: &AppMixShared,
        main: [Channel; 2],
        apps: &[[Channel; 2]],
        out: &mut [f32],
        frames: usize,
    ) {
        shared.started.store(true, Ordering::Release);
        self.sync(shared);
        let count = apps.len().min(MAX_APP_TAPS);
        let mut targets = [0.0_f32; MAX_APP_TAPS];
        let mut talk = [false; MAX_APP_TAPS];
        for index in 0..count {
            targets[index] =
                clamp_app_gain(f32::from_bits(shared.gains[index].load(Ordering::Relaxed)));
            talk[index] = shared.talk[index].load(Ordering::Relaxed);
        }
        let ducking = shared.ducking.load(Ordering::Relaxed);
        let duck_target = if ducking && self.hold > 0 {
            clamp_gain(f32::from_bits(shared.duck_gain.load(Ordering::Relaxed)))
        } else {
            1.0
        };
        let duck_k = if duck_target < self.duck {
            self.attack_k
        } else {
            self.release_k
        };

        let frames = frames.min(out.len() / 2);
        let mut talk_peak = 0.0_f32;
        let mut app_peaks = [0.0_f32; MAX_APP_TAPS];
        for frame in 0..frames {
            self.duck += (duck_target - self.duck) * duck_k;
            let mut left = main[0].sample(frame) * self.duck;
            let mut right = main[1].sample(frame) * self.duck;
            for index in 0..count {
                self.gains[index] += (targets[index] - self.gains[index]) * self.gain_k;
                let app_left = apps[index][0].sample(frame);
                let app_right = apps[index][1].sample(frame);
                let peak = app_left.abs().max(app_right.abs());
                if peak > app_peaks[index] {
                    app_peaks[index] = peak;
                }
                let gain = if talk[index] {
                    // Metered before its own gain, so a muted call still ducks.
                    talk_peak = talk_peak.max(app_left.abs()).max(app_right.abs());
                    self.gains[index]
                } else {
                    self.gains[index] * self.duck
                };
                left += app_left * gain;
                right += app_right * gain;
            }
            out[frame * 2] = left.clamp(-MAX_MIX_MAGNITUDE, MAX_MIX_MAGNITUDE);
            out[frame * 2 + 1] = right.clamp(-MAX_MIX_MAGNITUDE, MAX_MIX_MAGNITUDE);
        }

        for (index, peak) in app_peaks.iter().enumerate().take(count) {
            if *peak > 0.0 {
                shared.peaks[index].fetch_max(peak.to_bits(), Ordering::Relaxed);
            }
        }
        for (gain, target) in self.gains.iter_mut().zip(targets).take(count) {
            if (target - *gain).abs() < SNAP {
                *gain = target;
            }
        }
        if (duck_target - self.duck).abs() < SNAP {
            self.duck = duck_target;
        }
        // Detection drives the next block: one block of latency is far below
        // the attack time.
        self.hold = if ducking && talk_peak > TALK_THRESHOLD {
            self.hold_frames
        } else if ducking {
            self.hold.saturating_sub(frames as u32)
        } else {
            0
        };
    }

    /// Read the published layout straight from the aggregate input and mix it.
    /// Returns the frame count written, or 0 when no layout is published.
    ///
    /// # Safety
    /// `list` must be the IOProc's valid input `AudioBufferList`.
    pub unsafe fn mix_list(
        &mut self,
        shared: &AppMixShared,
        list: *const AudioBufferList,
        out: &mut [f32],
    ) -> usize {
        if !shared.is_published() {
            return 0;
        }
        let count = (shared.count.load(Ordering::Relaxed) as usize).min(MAX_APP_TAPS);
        let main = shared.main.load(Ordering::Relaxed);
        // SAFETY: `list` upholds the `channel_at` contract (see `# Safety`).
        let main = unsafe {
            [
                channel_at(list, main),
                channel_at(list, main.saturating_add(1)),
            ]
        };
        let mut apps = [[Channel::SILENT; 2]; MAX_APP_TAPS];
        for (pair, offset) in apps.iter_mut().zip(&shared.offsets).take(count) {
            let offset = offset.load(Ordering::Relaxed);
            // SAFETY: as in the block above, `list` upholds the `channel_at` contract for these
            // offsets (see `# Safety`).
            *pair = unsafe {
                [
                    channel_at(list, offset),
                    channel_at(list, offset.saturating_add(1)),
                ]
            };
        }
        let frames = main[0].frames().min(out.len() / 2);
        self.mix(shared, main, &apps[..count], out, frames);
        frames
    }
}

/// Pass-through after a fault: copy the published main tap into `out`, with no
/// app mix and no gain. Returns the frame count, or 0 when no layout is
/// published. Realtime: no allocation.
///
/// # Safety
/// `list` must be null or the IOProc's valid input `AudioBufferList`.
pub unsafe fn pass_main_only(
    shared: &AppMixShared,
    list: *const AudioBufferList,
    out: &mut [f32],
) -> usize {
    if !shared.is_published() {
        return 0;
    }
    let main = shared.main.load(Ordering::Relaxed);
    // SAFETY: `list` is the IOProc's valid input list, per the caller contract.
    let (left, right) = unsafe {
        (
            channel_at(list, main),
            channel_at(list, main.saturating_add(1)),
        )
    };
    let frames = left.frames().min(out.len() / 2);
    for frame in 0..frames {
        out[frame * 2] = left.sample(frame);
        out[frame * 2 + 1] = right.sample(frame);
    }
    frames
}

#[cfg(test)]
mod tests;
