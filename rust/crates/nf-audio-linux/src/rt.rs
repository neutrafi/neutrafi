//! Realtime half of the engine: the block renderer and the atomics the two
//! PipeWire process callbacks share with the control thread. The contract is
//! REALTIME_AUDIO.md: no allocation, lock, log, print or panic on the data
//! thread, except the panic path that `catch_unwind` already guards.

use crate::dropouts;
use crate::StereoProcessor;
use pipewire::stream::Stream;
use pipewire::sys::pw_stream;
use std::cell::Cell;
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::ptr;
use std::sync::atomic::{AtomicBool, AtomicPtr, AtomicU32, Ordering};

/// Largest block the processor sees. Bigger graph quanta are split into chunks.
pub const MAX_FRAMES: usize = 8192;

/// Bytes in one F32LE sample.
pub const SAMPLE_BYTES: usize = 4;
/// The most frames that wait for the next block. More than that is not the odd
/// frame of a resampler but a change of the block size.
const CARRY_FRAMES: usize = 8;

thread_local! {
    static IN_AUDIO_CALLBACK: Cell<bool> = const { Cell::new(false) };
}

/// True while the current thread runs one of this engine's data callbacks.
/// The desktop panic hook reads it to defer slow work off the data thread.
pub fn in_audio_callback() -> bool {
    IN_AUDIO_CALLBACK.with(Cell::get)
}

/// Sets the flag for one callback and restores the previous value on drop,
/// so a panic cannot leave it set.
pub struct CallbackGuard {
    previous: bool,
}

impl CallbackGuard {
    pub fn enter() -> Self {
        let previous = IN_AUDIO_CALLBACK.with(|flag| flag.replace(true));
        Self { previous }
    }
}

impl Drop for CallbackGuard {
    fn drop(&mut self) {
        IN_AUDIO_CALLBACK.with(|flag| flag.set(self.previous));
    }
}

/// State shared by the two callbacks and the control thread. Only atomics
/// cross the boundary; the control thread never locks against the data thread.
pub struct Shared {
    /// Set when the processor panicked. Audio then passes through, at the
    /// software volume.
    pub faulted: AtomicBool,
    /// Frames in the last playback block: the graph quantum once audio flows.
    pub buffer_frames: AtomicU32,
    /// Channels of the playback stream. Changes only while it is disconnected.
    pub channels: AtomicU32,
    /// The capture stream. Set before the capture stream connects and cleared
    /// only after it is disconnected, so the playback callback can reach it.
    pub capture: AtomicPtr<pw_stream>,
    /// The playback stream while it is connected to a target, else null. The
    /// capture callback triggers it through this pointer.
    pub playback: AtomicPtr<pw_stream>,
}

impl Shared {
    pub fn new() -> Self {
        Self {
            faulted: AtomicBool::new(false),
            buffer_frames: AtomicU32::new(0),
            channels: AtomicU32::new(2),
            capture: AtomicPtr::new(ptr::null_mut()),
            playback: AtomicPtr::new(ptr::null_mut()),
        }
    }
}

/// Turns a stream pointer from [`Shared`] into a reference.
///
/// # Safety
/// `raw` must be null or a pointer to a `pw_stream` that stays alive for the
/// returned lifetime. [`Shared`] stores a pointer only while its stream lives,
/// and the control thread disconnects the streams before it destroys them.
pub unsafe fn stream_ref<'a>(raw: *mut pw_stream) -> Option<&'a Stream> {
    // SAFETY: `Stream` wraps one `pw_stream` with `repr(transparent)`, so the
    // pointer has the layout `Stream` expects; the caller keeps it alive.
    unsafe { raw.cast::<Stream>().as_ref() }
}

/// The playback block renderer. The control thread builds it, calls
/// `prepare` and hands it to the playback stream; the data thread owns it.
pub struct Render {
    processor: Box<dyn StereoProcessor>,
    /// The device channels of the last block, which a fault keeps.
    pair: [u16; 2],
    input: Box<[f32]>,
    output: Box<[f32]>,
    /// The first `carried` frames are input the last block had no room for.
    carry: [[f32; 2]; CARRY_FRAMES],
    carried: usize,
}

impl Render {
    pub fn new(mut processor: Box<dyn StereoProcessor>, sample_rate: f64) -> Self {
        processor.prepare(sample_rate, MAX_FRAMES);
        Self {
            processor,
            pair: [0, 1],
            input: vec![0.0; MAX_FRAMES * 2].into_boxed_slice(),
            output: vec![0.0; MAX_FRAMES * 2].into_boxed_slice(),
            carry: [[0.0; 2]; CARRY_FRAMES],
            carried: 0,
        }
    }

    /// Fills `output` (F32LE frames of `channels` device channels) from `input`
    /// (F32LE stereo frames, possibly fewer or more). The sound plays on the
    /// processor's two channels. Input the block lacks reads as silence.
    /// A few frames too many wait for the next block: when the graph runs at
    /// another rate, PipeWire resamples each stream on its own, so one block can
    /// bring a frame more than the output takes and a later one a frame less.
    /// Blocks longer than `MAX_FRAMES` run in chunks. After a processor panic,
    /// or when `faulted` is already set, the input passes through with only the
    /// software volume.
    pub fn render(
        &mut self,
        faulted: &AtomicBool,
        input: &[u8],
        output: &mut [u8],
        channels: usize,
    ) {
        let stride = channels * SAMPLE_BYTES;
        let frames = output.len() / stride;
        let input = input.as_chunks::<SAMPLE_BYTES>().0.as_chunks::<2>().0;
        if self.carried + input.len() < frames {
            dropouts::note_underrun();
        }
        let carry = self.carry;
        let mut source = carry[..self.carried]
            .iter()
            .copied()
            .chain(input.iter().map(|frame| frame.map(f32::from_le_bytes)));
        let mut start = 0;
        while start < frames {
            let n = (frames - start).min(MAX_FRAMES);
            let samples = n * 2;
            for frame in self.input[..samples].as_chunks_mut::<2>().0 {
                *frame = source.next().unwrap_or_default();
            }
            let dst = &mut output[start * stride..(start + n) * stride];
            if faulted.load(Ordering::Relaxed) {
                self.pass_through(samples, channels, dst);
            } else {
                let Render {
                    processor,
                    pair,
                    input: scratch_in,
                    output: scratch_out,
                    ..
                } = self;
                let run = catch_unwind(AssertUnwindSafe(|| {
                    processor.process(&scratch_in[..samples], &mut scratch_out[..samples], n);
                    *pair = processor.channels();
                }));
                match run {
                    Ok(()) => write_channels(&self.output[..samples], self.pair, channels, dst),
                    Err(_) => {
                        faulted.store(true, Ordering::Relaxed);
                        dropouts::note_panic();
                        self.pass_through(samples, channels, dst);
                    }
                }
            }
            start += n;
        }
        self.carried = 0;
        if source.size_hint().0 <= CARRY_FRAMES {
            for (slot, frame) in self.carry.iter_mut().zip(source) {
                *slot = frame;
                self.carried += 1;
            }
        }
    }

    /// Writes the block uncorrected, at the software volume.
    fn pass_through(&mut self, samples: usize, channels: usize, dst: &mut [u8]) {
        let volume = self.processor.volume();
        let block = &mut self.input[..samples];
        for sample in block.iter_mut() {
            *sample *= volume;
        }
        write_channels(block, self.pair, channels, dst);
    }
}

/// Puts stereo `src` on the channels `pair` of a device with `channels`
/// channels, and silence on the others. A mono device gets the mean of both
/// sides. When the device lacks one of the pair, the first two play instead of
/// nothing. `dst` must hold as many device frames as `src` holds stereo frames.
fn write_channels(src: &[f32], pair: [u16; 2], channels: usize, dst: &mut [u8]) {
    let lost = pair.iter().any(|channel| usize::from(*channel) >= channels);
    let pair = if lost { [0, 1] } else { pair };
    if channels == 2 && pair == [0, 1] {
        return write_f32le(src, dst);
    }
    dst.fill(0);
    let frames = dst.chunks_exact_mut(channels * SAMPLE_BYTES);
    for (stereo, frame) in src.as_chunks::<2>().0.iter().zip(frames) {
        if channels == 1 {
            write_f32le(&[0.5 * (stereo[0] + stereo[1])], frame);
            continue;
        }
        for (channel, sample) in pair.iter().zip(stereo) {
            let at = usize::from(*channel) * SAMPLE_BYTES;
            write_f32le(&[*sample], &mut frame[at..at + SAMPLE_BYTES]);
        }
    }
}

/// Writes `src` as little-endian f32 bytes. `dst` must hold `src.len() * 4` bytes.
pub fn write_f32le(src: &[f32], dst: &mut [u8]) {
    let (words, _) = dst.as_chunks_mut::<4>();
    for (sample, bytes) in src.iter().zip(words.iter_mut()) {
        *bytes = sample.to_le_bytes();
    }
}

#[cfg(test)]
mod tests;
