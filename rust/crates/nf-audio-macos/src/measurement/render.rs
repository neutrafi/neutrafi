//! Core Audio entry points of the measurement render. The Objective-C shim
//! calls these from its IOProc; the buffer logic lives in `nf-measure`.

use crate::audio_callback::AudioCallbackGuard;
use crate::check_sweep::CHECK;
use nf_measure::{render_loop, render_output, LoopRoute, LoopSignal};
use std::panic::{catch_unwind, AssertUnwindSafe};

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
        if CHECK.start() {
            output.fill(0.0);
            return;
        }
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
