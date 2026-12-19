//! Output routing and the realtime render of measurement and loop playback:
//! the pure buffer renderers and the C entry points the Objective-C shim calls.

use super::MeasureError;
use crate::audio_callback::AudioCallbackGuard;
use std::panic::{catch_unwind, AssertUnwindSafe};

/// Zero-based output channels carrying the same measurement signal.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum OutputRoute {
    Channel(u16),
    Channels(Vec<u16>),
}

impl OutputRoute {
    pub(super) fn channels(&self) -> &[u16] {
        match self {
            Self::Channel(channel) => std::slice::from_ref(channel),
            Self::Channels(channels) => channels,
        }
    }

    /// Validate against the actual number of channels on the output device.
    pub fn validate(&self, channel_count: u32) -> Result<(), MeasureError> {
        let channels = self.channels();
        if channels.is_empty() {
            return Err(MeasureError::InvalidConfig("output route is empty".into()));
        }
        for &channel in channels {
            if u32::from(channel) >= channel_count {
                return Err(MeasureError::InvalidConfig(format!(
                    "output channel {channel} is out of range for device with {channel_count} channels"
                )));
            }
        }
        Ok(())
    }

    /// Render a mono timeline into a silent interleaved output buffer.
    pub fn render(&self, samples: &[f32], channel_count: u32) -> Result<Vec<f32>, MeasureError> {
        self.validate(channel_count)?;
        let channels = self.channels();
        let count = channel_count as usize;
        let len = samples
            .len()
            .checked_mul(count)
            .ok_or_else(|| MeasureError::InvalidConfig("output buffer is too large".into()))?;
        let mut output = vec![0.0; len];
        let mut mask = vec![0; count];
        for &channel in channels {
            mask[usize::from(channel)] = 1;
        }
        render_output(samples, 0, &mut output, count, 0, &mask);
        Ok(output)
    }
}

// Each Core Audio buffer can hold a subset of the device's channels.
pub(super) fn render_output(
    samples: &[f32],
    position: usize,
    output: &mut [f32],
    channels: usize,
    base: usize,
    mask: &[u8],
) {
    for (offset, frame) in output.chunks_exact_mut(channels).enumerate() {
        let sample = samples
            .get(position.saturating_add(offset))
            .copied()
            .unwrap_or(0.0);
        for (channel, value) in frame.iter_mut().enumerate() {
            *value = if mask.get(base.saturating_add(channel)).copied().unwrap_or(0) != 0 {
                sample
            } else {
                0.0
            };
        }
    }
}

// A looping timeline: `first` on the masked channels, `second` on
// `second_channel`, silence elsewhere. Each Core Audio buffer can hold a
// subset of the device's channels.
/// The looped playback: two timelines and the frame where playback sits.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
pub(super) struct LoopSignal<'a> {
    first: &'a [f32],
    second: &'a [f32],
    position: usize,
}

/// Where the timelines land in the output buffer.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
pub(super) struct LoopRoute<'a> {
    channels: usize,
    base: usize,
    mask: &'a [u8],
    second_channel: usize,
}

#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
pub(super) fn render_loop(signal: LoopSignal<'_>, output: &mut [f32], route: LoopRoute<'_>) {
    let LoopSignal {
        first,
        second,
        position,
    } = signal;
    let LoopRoute {
        channels,
        base,
        mask,
        second_channel,
    } = route;
    let period = first.len();
    for (offset, frame) in output.chunks_exact_mut(channels).enumerate() {
        let index = if period == 0 {
            0
        } else {
            position.wrapping_add(offset) % period
        };
        let sample = first.get(index).copied().unwrap_or(0.0);
        let other = second.get(index).copied().unwrap_or(0.0);
        for (channel, value) in frame.iter_mut().enumerate() {
            let device = base.saturating_add(channel);
            *value = if device == second_channel {
                other
            } else if mask.get(device).copied().unwrap_or(0) != 0 {
                sample
            } else {
                0.0
            };
        }
    }
}

/// Render one Core Audio output buffer without allocating.
///
/// # Safety
/// The input, output and mask pointers must refer to valid buffers of the
/// lengths specified by the caller, and output must not overlap either input.
#[cfg(target_os = "macos")]
#[no_mangle]
pub unsafe extern "C" fn nf_measure_render_output(
    playback: *const f32,
    total_frames: u32,
    position: u32,
    output: *mut f32,
    frames: u32,
    channels: u32,
    base: u32,
    mask: *const u8,
) {
    if playback.is_null() || output.is_null() || mask.is_null() || channels == 0 {
        return;
    }
    // SAFETY: the caller guarantees `playback` holds `total_frames` samples (see # Safety).
    // The null check above covers the pointer.
    let samples = unsafe { std::slice::from_raw_parts(playback, total_frames as usize) };
    // SAFETY: the caller guarantees `output` holds `frames * channels` samples and does not
    // overlap the inputs (see # Safety). `channels` is non-zero, as checked above.
    let output =
        unsafe { std::slice::from_raw_parts_mut(output, frames as usize * channels as usize) };
    // SAFETY: the caller guarantees `mask` holds 1024 bytes (see # Safety).
    let mask = unsafe { std::slice::from_raw_parts(mask, 1024) };
    // A panic must not unwind into Objective-C. Silence is the neutral output.
    let finished = catch_unwind(AssertUnwindSafe(|| {
        let _audio = AudioCallbackGuard::enter();
        #[cfg(test)]
        crate::fail_point::hit();
        render_output(
            samples,
            position as usize,
            output,
            channels as usize,
            base as usize,
            mask,
        );
    }))
    .is_ok();
    if !finished {
        crate::dropouts::note_panic();
        output.fill(0.0);
    }
}

/// Arguments of [`nf_measure_render_loop`]. The Objective-C caller builds the
/// same layout on its stack as `NfMeasureLoopArgs` in `measurement.m`; change
/// both together. Layout is pinned by a test.
#[repr(C)]
pub struct MeasureLoopArgs {
    pub playback: *const f32,
    /// Optional second channel of the loop; null when there is none.
    pub second: *const f32,
    pub total_frames: u32,
    pub position: u32,
    pub output: *mut f32,
    pub frames: u32,
    pub channels: u32,
    pub base: u32,
    pub mask: *const u8,
    pub second_channel: u32,
}

/// Render one Core Audio output buffer of a looping playback without allocating.
///
/// # Safety
/// `args` must point to a valid `MeasureLoopArgs`. `playback` and `second`
/// (which may be null) must hold `total_frames` samples, output must hold
/// `frames * channels` samples, mask must hold 1024 bytes, and output must not
/// overlap any input.
#[cfg(target_os = "macos")]
#[no_mangle]
pub unsafe extern "C" fn nf_measure_render_loop(args: *const MeasureLoopArgs) {
    if args.is_null() {
        return;
    }
    // SAFETY: the caller passes a valid pointer (checked for null above) to a
    // struct it built on its stack for this call only; it is read, not kept.
    let args = unsafe { &*args };
    let (playback, output, mask) = (args.playback, args.output, args.mask);
    if playback.is_null() || output.is_null() || mask.is_null() || args.channels == 0 {
        return;
    }
    let total_frames = args.total_frames;
    let frames = args.frames;
    let channels = args.channels;
    let base = args.base;
    let position = args.position;
    let second_channel = args.second_channel;
    // SAFETY: the caller guarantees `playback` holds `total_frames` samples (see # Safety).
    // The null check above covers the pointer.
    let first = unsafe { std::slice::from_raw_parts(playback, total_frames as usize) };
    let second: &[f32] = if args.second.is_null() {
        &[]
    } else {
        // SAFETY: `second` is non-null in this branch and holds `total_frames` samples by the same
        // caller contract.
        unsafe { std::slice::from_raw_parts(args.second, total_frames as usize) }
    };
    // SAFETY: the caller guarantees `output` holds `frames * channels` samples and does not
    // overlap any input (see # Safety). `channels` is non-zero, as checked above.
    let output =
        unsafe { std::slice::from_raw_parts_mut(output, frames as usize * channels as usize) };
    // SAFETY: the caller guarantees `mask` holds 1024 bytes (see # Safety).
    let mask = unsafe { std::slice::from_raw_parts(mask, 1024) };
    let second_channel = if second.is_empty() {
        usize::MAX
    } else {
        second_channel as usize
    };
    // A panic must not unwind into Objective-C. Silence is the neutral output.
    let finished = catch_unwind(AssertUnwindSafe(|| {
        let _audio = AudioCallbackGuard::enter();
        #[cfg(test)]
        crate::fail_point::hit();
        render_loop(
            LoopSignal {
                first,
                second,
                position: position as usize,
            },
            output,
            LoopRoute {
                channels: channels as usize,
                base: base as usize,
                mask,
                second_channel,
            },
        );
    }))
    .is_ok();
    if !finished {
        crate::dropouts::note_panic();
        output.fill(0.0);
    }
}

#[cfg(test)]
mod loop_args_layout_tests {
    use super::MeasureLoopArgs;
    use std::mem::{align_of, offset_of, size_of};

    /// The Objective-C side mirrors this layout (`NfMeasureLoopArgs`, LP64).
    /// A change here without the matching change in `measurement.m` corrupts
    /// every argument the IOProc reads.
    #[test]
    pub(super) fn loop_args_match_the_objc_layout() {
        assert_eq!(size_of::<MeasureLoopArgs>(), 64);
        assert_eq!(align_of::<MeasureLoopArgs>(), 8);
        assert_eq!(offset_of!(MeasureLoopArgs, playback), 0);
        assert_eq!(offset_of!(MeasureLoopArgs, second), 8);
        assert_eq!(offset_of!(MeasureLoopArgs, total_frames), 16);
        assert_eq!(offset_of!(MeasureLoopArgs, position), 20);
        assert_eq!(offset_of!(MeasureLoopArgs, output), 24);
        assert_eq!(offset_of!(MeasureLoopArgs, frames), 32);
        assert_eq!(offset_of!(MeasureLoopArgs, channels), 36);
        assert_eq!(offset_of!(MeasureLoopArgs, base), 40);
        assert_eq!(offset_of!(MeasureLoopArgs, mask), 48);
        assert_eq!(offset_of!(MeasureLoopArgs, second_channel), 56);
    }
}

#[cfg(test)]
mod output_route_tests {
    use super::{render_loop, render_output, LoopRoute, LoopSignal, OutputRoute};

    #[test]
    pub(super) fn validates_and_renders_selected_channels() {
        let route = OutputRoute::Channels(vec![1, 3]);
        assert!(route.validate(3).is_err());
        assert!(OutputRoute::Channels(vec![]).validate(4).is_err());
        assert_eq!(
            route.render(&[0.5, -0.5], 4).unwrap(),
            vec![0.0, 0.5, 0.0, 0.5, 0.0, -0.5, 0.0, -0.5]
        );
        assert_eq!(
            OutputRoute::Channel(0).render(&[1.0], 2).unwrap(),
            vec![1.0, 0.0]
        );
        let mut output = [9.0; 6];
        render_output(&[0.5, -0.5], 1, &mut output, 2, 2, &[0, 0, 0, 1]);
        assert_eq!(output, [0.0, -0.5, 0.0, 0.0, 0.0, 0.0]);
    }

    #[test]
    pub(super) fn loop_rendering_wraps_and_puts_the_second_timeline_on_its_channel() {
        let mut output = [9.0; 8];
        render_loop(
            LoopSignal {
                first: &[1.0, 2.0, 3.0],
                second: &[-1.0, -2.0, -3.0],
                position: 2,
            },
            &mut output,
            LoopRoute {
                channels: 2,
                base: 0,
                mask: &[1, 0],
                second_channel: 1,
            },
        );
        assert_eq!(output, [3.0, -3.0, 1.0, -1.0, 2.0, -2.0, 3.0, -3.0]);
        let mut empty = [9.0; 4];
        render_loop(
            LoopSignal {
                first: &[],
                second: &[],
                position: 0,
            },
            &mut empty,
            LoopRoute {
                channels: 2,
                base: 0,
                mask: &[1, 0],
                second_channel: 1,
            },
        );
        assert_eq!(empty, [0.0; 4]);
    }
}
