//! Realtime render for group playback: the IOProc body that runs the shared
//! processor once per block and writes each destination's channel pair.

use super::layout::Mapping;
use super::{gain_target, AudioBuffer, AudioBufferList, MAX_FRAMES};
use crate::audio_callback::AudioCallbackGuard;
use crate::dropouts;
use crate::StereoProcessor;
use std::ffi::c_void;
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::Arc;

/// Realtime state owned by the IOProc. `render` never allocates, locks or
/// makes a system call.
pub(crate) struct GroupRenderer {
    processor: Box<dyn StereoProcessor>,
    mapping: Mapping,
    gains: Arc<[AtomicU32]>,
    current: Vec<f32>,
    input: Vec<f32>,
    output: Vec<f32>,
    fault: Arc<AtomicBool>,
    /// Set when `render` panicked. Output then passes through uncorrected.
    pub(super) panicked: Arc<AtomicBool>,
}

impl GroupRenderer {
    pub(super) fn new(
        mapping: Mapping,
        mut processor: Box<dyn StereoProcessor>,
        gains: Arc<[AtomicU32]>,
        fault: Arc<AtomicBool>,
        panicked: Arc<AtomicBool>,
        sample_rate: f64,
    ) -> Self {
        processor.prepare(sample_rate, MAX_FRAMES);
        let current = gains
            .iter()
            .map(|gain| gain_target(gain.load(Ordering::Relaxed)))
            .collect();
        Self {
            processor,
            mapping,
            gains,
            current,
            input: vec![0.0; MAX_FRAMES * 2],
            output: vec![0.0; MAX_FRAMES * 2],
            fault,
            panicked,
        }
    }

    /// Frames in this callback, or `None` when the buffers no longer match
    /// the layout validated at start (a device went away or reconfigured).
    pub(super) fn frames(&self, inputs: &[AudioBuffer], outputs: &[AudioBuffer]) -> Option<usize> {
        if outputs.len() != self.mapping.outputs.len() || inputs.len() != self.mapping.inputs {
            return None;
        }
        let tap = &inputs[self.mapping.tap];
        if tap.channels != 2 || tap.data.is_null() {
            return None;
        }
        let frames = tap.bytes as usize / (2 * size_of::<f32>());
        if frames > MAX_FRAMES {
            return None;
        }
        for (buffer, &channels) in outputs.iter().zip(&self.mapping.outputs) {
            if buffer.channels != channels
                || buffer.data.is_null()
                || (buffer.bytes as usize) < frames * channels as usize * size_of::<f32>()
            {
                return None;
            }
        }
        Some(frames)
    }

    /// Silence every output, process the tap once, then write it to each
    /// destination with its gain ramped linearly across the block. An
    /// unexpected layout leaves silence and raises the fault flag.
    pub(crate) fn render(&mut self, inputs: &[AudioBuffer], outputs: &[AudioBuffer]) {
        silence(outputs);
        let Some(frames) = self.frames(inputs, outputs) else {
            self.fault.store(true, Ordering::Relaxed);
            return;
        };
        if frames == 0 {
            dropouts::note_underrun();
            return;
        }
        if self.short_of_output(outputs, frames) {
            // The tap delivered fewer frames than the destinations asked for;
            // the tail stays silent.
            dropouts::note_underrun();
        }
        let count = frames * 2;
        // SAFETY: `frames` checked the tap holds `count` interleaved floats.
        let tap = unsafe {
            std::slice::from_raw_parts(inputs[self.mapping.tap].data.cast::<f32>(), count)
        };
        self.input[..count].copy_from_slice(tap);
        self.output[..count].fill(0.0);
        self.processor
            .process(&self.input[..count], &mut self.output[..count], frames);

        for (index, slots) in self.mapping.destinations.iter().enumerate() {
            let target = gain_target(self.gains[index].load(Ordering::Relaxed));
            let start = self.current[index];
            let step = (target - start) / frames as f32;
            for (side, slot) in slots.iter().enumerate() {
                let data = outputs[slot.buffer].data.cast::<f32>();
                for frame in 0..frames {
                    let gain = if frame + 1 == frames {
                        target
                    } else {
                        start + step * (frame + 1) as f32
                    };
                    // SAFETY: `frames` checked this buffer's channel count and
                    // capacity; `slot.channel < slot.stride`.
                    unsafe {
                        *data.add(frame * slot.stride + slot.channel) =
                            self.output[frame * 2 + side] * gain;
                    }
                }
            }
            self.current[index] = target;
        }
    }

    /// True when some destination has room for more frames than the tap
    /// delivered. `frames` was checked against the layout, so capacity is at
    /// least `frames`.
    pub(super) fn short_of_output(&self, outputs: &[AudioBuffer], frames: usize) -> bool {
        outputs
            .iter()
            .zip(&self.mapping.outputs)
            .any(|(buffer, &channels)| {
                let frame_bytes = channels as usize * size_of::<f32>();
                frame_bytes > 0 && buffer.bytes as usize / frame_bytes > frames
            })
    }

    /// `render` behind a panic guard. After a panic, or once panicked, each
    /// destination gets the tap unprocessed, at the software volume and at its
    /// trim and mute gain.
    pub(super) fn render_guarded(&mut self, inputs: &[AudioBuffer], outputs: &[AudioBuffer]) {
        let finished = !self.panicked.load(Ordering::Relaxed)
            && catch_unwind(AssertUnwindSafe(|| {
                let _audio = AudioCallbackGuard::enter();
                #[cfg(test)]
                crate::fail_point::hit();
                self.render(inputs, outputs)
            }))
            .is_ok();
        if !finished {
            dropouts::note_panic();
            self.panicked.store(true, Ordering::Relaxed);
            self.pass_through(inputs, outputs);
        }
    }

    /// Uncorrected pass-through at the software volume. Silence where the
    /// buffers do not match the layout, as in `render`.
    pub(super) fn pass_through(&self, inputs: &[AudioBuffer], outputs: &[AudioBuffer]) {
        silence(outputs);
        let Some(frames) = self.frames(inputs, outputs) else {
            return;
        };
        // SAFETY: `frames` checked the tap holds `frames * 2` interleaved floats.
        let tap = unsafe {
            std::slice::from_raw_parts(inputs[self.mapping.tap].data.cast::<f32>(), frames * 2)
        };
        let volume = self.processor.volume();
        for (index, slots) in self.mapping.destinations.iter().enumerate() {
            let gain = gain_target(self.gains[index].load(Ordering::Relaxed)) * volume;
            for (side, slot) in slots.iter().enumerate() {
                let data = outputs[slot.buffer].data.cast::<f32>();
                for frame in 0..frames {
                    // SAFETY: as in `render`, the channel and capacity were checked.
                    unsafe {
                        *data.add(frame * slot.stride + slot.channel) =
                            tap[frame * 2 + side] * gain;
                    }
                }
            }
        }
    }
}

/// Zero every output buffer. Core Audio owns the writable bytes at `data`.
pub(super) fn silence(outputs: &[AudioBuffer]) {
    for buffer in outputs {
        if !buffer.data.is_null() {
            // SAFETY: Core Audio owns `bytes` writable bytes at `data`.
            unsafe { std::ptr::write_bytes(buffer.data.cast::<u8>(), 0, buffer.bytes as usize) };
        }
    }
}

pub(super) unsafe fn buffer_slice<'a>(list: *const AudioBufferList) -> &'a [AudioBuffer] {
    // SAFETY: `list` is valid for `'a`, per the caller contract.
    unsafe {
        std::slice::from_raw_parts(
            std::ptr::addr_of!((*list).buffers).cast::<AudioBuffer>(),
            (*list).count as usize,
        )
    }
}

pub(super) unsafe extern "C" fn render_callback(
    ctx: *mut c_void,
    input: *const AudioBufferList,
    output: *mut AudioBufferList,
) {
    if ctx.is_null() || output.is_null() {
        return;
    }
    // SAFETY: the render context and both buffer lists are valid for this
    // callback, as the HAL guarantees.
    unsafe {
        let renderer = &mut *ctx.cast::<GroupRenderer>();
        let inputs = if input.is_null() {
            &[][..]
        } else {
            buffer_slice(input)
        };
        renderer.render_guarded(inputs, buffer_slice(output));
    }
}
