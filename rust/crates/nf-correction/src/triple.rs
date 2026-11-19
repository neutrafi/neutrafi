//! Minimal single-producer / single-consumer triple buffer.
//!
//! The audio thread is the consumer and never allocates, locks or blocks.
//! Control-thread code builds a complete new [`crate::CorrectionBank`] off the
//! audio thread and publishes it through [`Producer::write`]. This is the same
//! hand-off pattern used by the monitor-correction plugin: the producer only
//! touches its write slot, the consumer only touches its read slot, and the
//! atomic back index hands a finished slot over.

use std::cell::UnsafeCell;
use std::sync::atomic::{AtomicU8, Ordering};
use std::sync::Arc;

const SLOT_COUNT: usize = 3;
const INDEX_MASK: u8 = 0b11;
const FRESH_BIT: u8 = 0b100;

struct Shared<T> {
    slots: [UnsafeCell<T>; SLOT_COUNT],
    /// `(back index) | FRESH_BIT`.
    back: AtomicU8,
}

// SAFETY: see the module documentation. `Producer` and `Consumer` are the only
// handles, each slot is owned by exactly one side at a time, and hand-off goes
// through the release/acquire operations on `back`.
unsafe impl<T: Send> Send for Shared<T> {}
unsafe impl<T: Send> Sync for Shared<T> {}

/// The control-thread side of a triple buffer.
pub struct Producer<T> {
    shared: Arc<Shared<T>>,
    write: u8,
}

/// The audio-thread side of a triple buffer.
pub struct Consumer<T> {
    shared: Arc<Shared<T>>,
    read: u8,
}

/// Create a connected producer/consumer pair.
pub fn triple_buffer<T: Clone>(initial: T) -> (Producer<T>, Consumer<T>) {
    let shared = Arc::new(Shared {
        slots: [
            UnsafeCell::new(initial.clone()),
            UnsafeCell::new(initial.clone()),
            UnsafeCell::new(initial),
        ],
        back: AtomicU8::new(2),
    });

    (
        Producer {
            shared: Arc::clone(&shared),
            write: 0,
        },
        Consumer { shared, read: 1 },
    )
}

impl<T> Producer<T> {
    /// Publish a new value and return the value previously in the write slot.
    pub fn write(&mut self, value: T) -> T {
        let slot = self.write as usize;
        // SAFETY: this slot is owned by the producer until the `back` swap
        // below publishes it. The consumer never accesses the write slot.
        let old = unsafe { std::ptr::replace(self.shared.slots[slot].get(), value) };
        let previous = self
            .shared
            .back
            .swap(self.write | FRESH_BIT, Ordering::AcqRel);
        self.write = previous & INDEX_MASK;
        old
    }
}

impl<T> Consumer<T> {
    /// Adopt the most recently published value, if any, and return a mutable
    /// reference to the current read slot.
    pub fn read(&mut self) -> &mut T {
        let state = self.shared.back.load(Ordering::Acquire);
        if state & FRESH_BIT != 0 {
            // SAFETY: the swap is acquire-release ordered with the producer's
            // publish; the returned state names the just-published slot.
            let previous = self.shared.back.swap(self.read, Ordering::AcqRel);
            self.read = previous & INDEX_MASK;
        }
        // SAFETY: only the consumer accesses its read slot. The returned
        // borrow of `self` prevents any second concurrent read.
        unsafe { &mut *self.shared.slots[self.read as usize].get() }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn starts_with_the_initial_value() {
        let (_producer, mut consumer) = triple_buffer(7_u32);
        assert_eq!(*consumer.read(), 7);
    }

    #[test]
    fn publishes_and_reclaims_values() {
        let (mut producer, mut consumer) = triple_buffer(0_u32);
        let old = producer.write(1);
        assert_eq!(old, 0);
        assert_eq!(*consumer.read(), 1);
        assert_eq!(*consumer.read(), 1);
        let _ = producer.write(2);
        let _ = producer.write(3);
        assert_eq!(*consumer.read(), 3);
        let reclaimed = producer.write(4);
        assert!(reclaimed <= 3);
        assert_eq!(*consumer.read(), 4);
    }

    #[test]
    fn alternating_publish_read_sees_every_value() {
        let (mut producer, mut consumer) = triple_buffer(0_u32);
        for value in 1..=1_000 {
            let _ = producer.write(value);
            assert_eq!(*consumer.read(), value);
        }
    }

    #[test]
    fn every_slot_handoff_is_observed_under_contention() {
        const PUBLISHED: u32 = 10_000;

        let (mut producer, mut consumer) = triple_buffer(0_u32);
        let writer = std::thread::spawn(move || {
            for value in 1..=PUBLISHED {
                producer.write(value);
            }
        });

        let mut last = 0;
        let mut history = Vec::new();
        while last < PUBLISHED {
            let value = *consumer.read();
            if value < last {
                history.push(value);
                panic!(
                    "triple buffer went backwards: last={last}, value={value}, history={history:?}"
                );
            }
            history.push(value);
            if history.len() > 32 {
                history.remove(0);
            }
            last = value;
        }
        writer.join().expect("writer finishes");
        assert_eq!(last, PUBLISHED);
    }
}
