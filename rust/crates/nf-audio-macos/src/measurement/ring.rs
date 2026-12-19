//! Single-producer/single-consumer sample ring.
//!
//! The Core Audio IOProc is the only producer and the measurement worker is the
//! only consumer. Both sides use acquire/release atomics and preallocated
//! storage: pushing a block performs no allocation and takes no lock, which is
//! the realtime contract for the capture callback.

use std::cell::UnsafeCell;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::Arc;

/// Interleaved `f32` frame ring with a power-of-two capacity.
pub struct SampleRing {
    data: Box<[UnsafeCell<f32>]>,
    channels: usize,
    capacity_frames: usize,
    mask: usize,
    write: AtomicUsize,
    read: AtomicUsize,
    overrun: AtomicBool,
}

// SAFETY: the ring is internally synchronized by the SPSC protocol: the producer only
// touches `write`/`overrun` and the consumer only touches `read`, with the
// sample cells protected by the acquire/release pair. `split` runs once per ring
// (CaptureSink::new), and the ring module is private, so there is one producer and
// one consumer. The cells are UnsafeCell, so the shared buffer may be written through &self.
unsafe impl Send for SampleRing {}
// SAFETY: shared access is only the producer and consumer halves above, each on its own
// index, so a `&SampleRing` on two threads is sound for the same reason as Send.
unsafe impl Sync for SampleRing {}

impl SampleRing {
    /// Create a ring holding at least `capacity_frames` frames of `channels`
    /// interleaved samples. The capacity is rounded up to a power of two.
    pub fn new(channels: usize, capacity_frames: usize) -> Arc<Self> {
        assert!(channels >= 1, "ring needs at least one channel");
        let requested = capacity_frames.max(1);
        let capacity_frames = requested.next_power_of_two();
        let mut data = Vec::with_capacity(capacity_frames * channels);
        data.resize_with(capacity_frames * channels, || UnsafeCell::new(0.0));
        Arc::new(Self {
            data: data.into_boxed_slice(),
            channels,
            capacity_frames,
            mask: capacity_frames - 1,
            write: AtomicUsize::new(0),
            read: AtomicUsize::new(0),
            overrun: AtomicBool::new(false),
        })
    }

    /// Channels per frame.
    #[allow(dead_code)] // used by the ring tests and kept for diagnostics
    pub fn channels(&self) -> usize {
        self.channels
    }

    /// Rounded capacity in frames.
    #[allow(dead_code)] // used by the ring tests and kept for diagnostics
    pub fn capacity_frames(&self) -> usize {
        self.capacity_frames
    }

    /// Split into the single producer and single consumer halves.
    pub fn split(self: &Arc<Self>) -> (RingProducer, RingConsumer) {
        (
            RingProducer {
                ring: Arc::clone(self),
            },
            RingConsumer {
                ring: Arc::clone(self),
            },
        )
    }

    /// Whether a push ever found the ring full.
    pub fn overran(&self) -> bool {
        self.overrun.load(Ordering::Acquire)
    }

    /// Frames currently readable.
    pub fn available(&self) -> usize {
        let write = self.write.load(Ordering::Acquire);
        let read = self.read.load(Ordering::Acquire);
        write.saturating_sub(read).min(self.capacity_frames)
    }

    fn push(&self, frames: &[f32]) -> bool {
        if !frames.len().is_multiple_of(self.channels) {
            return false;
        }
        let frame_count = frames.len() / self.channels;
        if frame_count == 0 {
            return true;
        }
        let write = self.write.load(Ordering::Relaxed);
        let read = self.read.load(Ordering::Acquire);
        if write.saturating_sub(read) + frame_count > self.capacity_frames {
            self.overrun.store(true, Ordering::Release);
            return false;
        }
        let slot = write & self.mask;
        let first = (self.capacity_frames - slot).min(frame_count);
        let first_samples = first * self.channels;
        let target = self.data.as_ptr() as *mut f32;
        // SAFETY: the producer exclusively owns `[write, write + first)` and the
        // check above proves the slots are not concurrently read. The consumer
        // publishes `read` only after copying, and the producer re-reads it
        // before writing.
        unsafe {
            std::ptr::copy_nonoverlapping(
                frames.as_ptr(),
                target.add(slot * self.channels),
                first_samples,
            );
            if frame_count > first {
                std::ptr::copy_nonoverlapping(
                    frames.as_ptr().add(first_samples),
                    target,
                    (frame_count - first) * self.channels,
                );
            }
        }
        self.write.store(write + frame_count, Ordering::Release);
        true
    }

    fn pop(&self, out: &mut [f32]) -> usize {
        if !out.len().is_multiple_of(self.channels) {
            return 0;
        }
        let write = self.write.load(Ordering::Acquire);
        let read = self.read.load(Ordering::Relaxed);
        let available = write.saturating_sub(read).min(self.capacity_frames);
        let frame_count = (out.len() / self.channels).min(available);
        if frame_count == 0 {
            return 0;
        }
        let slot = read & self.mask;
        let first = (self.capacity_frames - slot).min(frame_count);
        let first_samples = first * self.channels;
        let source = self.data.as_ptr().cast::<f32>();
        // SAFETY: the consumer exclusively owns `[read, read + first)` because
        // the producer never advances `write` over that range (capacity check
        // on the producer side).
        unsafe {
            std::ptr::copy_nonoverlapping(
                source.add(slot * self.channels),
                out.as_mut_ptr(),
                first_samples,
            );
            if frame_count > first {
                std::ptr::copy_nonoverlapping(
                    source,
                    out.as_mut_ptr().add(first_samples),
                    (frame_count - first) * self.channels,
                );
            }
        }
        self.read.store(read + frame_count, Ordering::Release);
        frame_count
    }
}

/// Producer half handed to the capture callback.
pub struct RingProducer {
    ring: Arc<SampleRing>,
}

impl RingProducer {
    /// Push interleaved samples. Returns `false` without dropping earlier data
    /// when the ring is full.
    pub fn push_interleaved(&self, frames: &[f32]) -> bool {
        self.ring.push(frames)
    }

    /// Whether a push ever overran the ring.
    pub fn overran(&self) -> bool {
        self.ring.overran()
    }
}

/// Consumer half owned by the measurement worker.
pub struct RingConsumer {
    ring: Arc<SampleRing>,
}

impl RingConsumer {
    /// Interleaved channels in the ring.
    pub fn channels(&self) -> usize {
        self.ring.channels
    }

    /// Frames currently readable.
    pub fn available(&self) -> usize {
        self.ring.available()
    }

    /// Pop interleaved samples into `out`, returning the number of frames.
    pub fn pop_interleaved(&self, out: &mut [f32]) -> usize {
        self.ring.pop(out)
    }

    /// Drain everything currently buffered into a fresh interleaved vector.
    pub fn drain(&self) -> Vec<f32> {
        let available = self.available();
        let mut out = vec![0.0; available * self.channels()];
        let mut filled = 0;
        while filled < available {
            let start = filled * self.channels();
            let popped = self.pop_interleaved(&mut out[start..]);
            if popped == 0 {
                break;
            }
            filled += popped;
        }
        out.truncate(filled * self.channels());
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ring_round_trips_interleaved_frames() {
        let ring = SampleRing::new(2, 4);
        let (producer, consumer) = ring.split();
        assert!(producer.push_interleaved(&[1.0, -1.0, 2.0, -2.0, 3.0, -3.0]));
        assert_eq!(consumer.available(), 3);
        let mut out = [0.0; 6];
        assert_eq!(consumer.pop_interleaved(&mut out), 3);
        assert_eq!(out, [1.0, -1.0, 2.0, -2.0, 3.0, -3.0]);
        assert_eq!(consumer.available(), 0);
        assert!(!ring.overran());
    }

    #[test]
    fn ring_capacity_rounds_to_power_of_two_and_wraps() {
        let ring = SampleRing::new(1, 5);
        assert_eq!(ring.capacity_frames(), 8);
        let (producer, consumer) = ring.split();
        for value in 0..8 {
            assert!(producer.push_interleaved(&[value as f32]));
        }
        let mut out = [0.0; 4];
        assert_eq!(consumer.pop_interleaved(&mut out), 4);
        assert_eq!(out, [0.0, 1.0, 2.0, 3.0]);
        // Wrapping across the end of the storage.
        assert!(producer.push_interleaved(&[8.0, 9.0, 10.0, 11.0]));
        let mut out = [0.0; 8];
        assert_eq!(consumer.pop_interleaved(&mut out), 8);
        assert_eq!(out, [4.0, 5.0, 6.0, 7.0, 8.0, 9.0, 10.0, 11.0]);
    }

    #[test]
    fn full_ring_reports_overrun_and_keeps_old_data() {
        let ring = SampleRing::new(1, 2);
        let (producer, consumer) = ring.split();
        assert!(producer.push_interleaved(&[1.0, 2.0]));
        assert!(!producer.push_interleaved(&[3.0]));
        assert!(producer.overran());
        let mut out = [0.0; 2];
        assert_eq!(consumer.pop_interleaved(&mut out), 2);
        assert_eq!(out, [1.0, 2.0]);
    }

    #[test]
    fn ring_rejects_partial_frames() {
        let ring = SampleRing::new(2, 4);
        let (producer, _consumer) = ring.split();
        assert!(!producer.push_interleaved(&[1.0, 2.0, 3.0]));
    }

    #[test]
    fn drain_returns_all_pushed_samples() {
        let ring = SampleRing::new(2, 8);
        let (producer, consumer) = ring.split();
        assert!(producer.push_interleaved(&[0.25, -0.25, 0.5, -0.5]));
        assert!(producer.push_interleaved(&[0.75, -0.75]));
        assert_eq!(consumer.drain(), vec![0.25, -0.25, 0.5, -0.5, 0.75, -0.75]);
    }
}
