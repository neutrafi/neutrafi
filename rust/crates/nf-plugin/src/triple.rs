//! A minimal single-producer / single-consumer triple buffer.
//!
//! The audio thread is the consumer and never allocates, locks or blocks.
//! Control-thread code (state restore, initialisation) builds a complete new
//! value off the audio thread and publishes it through [`Producer::write`].
//!
//! The three slots rotate between the two sides. The producer only ever
//! touches its own write slot, the consumer only ever touches its own read
//! slot, and the atomic back index hands a finished slot over. That invariant
//! is what makes the unchecked slot access sound; it is also why this type is
//! deliberately tiny and private to this crate.

use std::cell::UnsafeCell;
use std::sync::atomic::{AtomicU8, Ordering};
use std::sync::Arc;

/// Number of slots. Indices fit in the lower two bits of `back`.
const SLOT_COUNT: usize = 3;
const INDEX_MASK: u8 = 0b11;
/// Bit 2 of `back` marks "the consumer has not claimed this slot yet".
const FRESH_BIT: u8 = 0b100;

/// State shared by exactly one producer and one consumer.
struct Shared<T> {
    slots: [UnsafeCell<T>; SLOT_COUNT],
    /// `(back index) | FRESH_BIT`.
    ///
    /// Keeping the fresh flag in the same atomic word as the back index is
    /// essential: with a separate flag a publish between the consumer's flag
    /// check and its index swap can make the consumer claim the recycle slot
    /// instead of the newly published one.
    back: AtomicU8,
}

// SAFETY: see the module documentation. `Producer` and `Consumer` are the only
// handles, each slot is owned by exactly one side at a time, and hand-off goes
// through the release/acquire operations on `back` and `fresh`.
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
///
/// The initial value is cloned into all three slots, so `T` must be `Clone`.
/// This runs on the control thread; the audio thread only ever receives the
/// consumer.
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
    ///
    /// The returned value is no longer reachable from the consumer, so the
    /// caller can reuse it (for example, reconfigure it for the next publish).
    /// This function never blocks, allocates or deallocates.
    pub fn write(&mut self, value: T) -> T {
        let slot = self.write as usize;
        // SAFETY: this slot is owned by the producer until the `back` swap
        // below publishes it. The consumer never accesses the write slot.
        let old = unsafe { std::ptr::replace(self.shared.slots[slot].get(), value) };

        // Hand the freshly written, marked-fresh slot to the consumer and
        // take the previous back slot over as the next write slot.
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
    ///
    /// The reference stays valid for as long as the consumer is borrowed. The
    /// producer may publish concurrently, but it never touches the read slot.
    pub fn read(&mut self) -> &mut T {
        // If `back` is still fresh, claim it. The producer can only set the
        // fresh bit between this load and the swap below, never clear it, so
        // a set bit at load time guarantees the swap observes a fresh slot.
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
        assert_eq!(old, 0, "the initial value is returned to the producer");
        assert_eq!(*consumer.read(), 1);
        assert_eq!(*consumer.read(), 1, "reading does not consume the value");

        // Publish twice without reading: the consumer sees the latest value
        // and the intermediate value is recycled into the write slot.
        let _ = producer.write(2);
        let _ = producer.write(3);
        assert_eq!(*consumer.read(), 3);

        let reclaimed = producer.write(4);
        assert!(reclaimed <= 3, "recycled value should be an older one");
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
