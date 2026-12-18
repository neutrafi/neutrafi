//! Minimal single-producer / single-consumer triple buffer.
//!
//! The audio thread is the consumer and never allocates, locks or blocks.
//! Control-thread code builds a complete new [`crate::CorrectionBank`] off the
//! audio thread and publishes it through [`Producer::write`]. This is the same
//! hand-off pattern used by the monitor-correction plugin: the producer only
//! touches its write slot, the consumer only touches its read slot, and the
//! atomic back index hands a finished slot over.
//!
//! The three slot indices always form a permutation of `{0, 1, 2}`: the
//! producer's `write`, the consumer's `read`, and the index held in `back`.
//! Each side owns its own index exclusively, and an index changes owner only
//! through a swap on `back`.

use std::sync::Arc;

/// The primitives the hand-off is built on. `std` normally; `loom` under
/// `--cfg loom`, so the model tests can explore every interleaving.
mod sync {
    #[cfg(loom)]
    pub(super) use loom::{
        cell::UnsafeCell,
        sync::atomic::{AtomicU8, Ordering},
    };
    #[cfg(not(loom))]
    pub(super) use std::{
        cell::UnsafeCell,
        sync::atomic::{AtomicU8, Ordering},
    };
}

use sync::{AtomicU8, Ordering, UnsafeCell};

const SLOT_COUNT: usize = 3;
const INDEX_MASK: u8 = 0b11;
const FRESH_BIT: u8 = 0b100;

struct Shared<T> {
    slots: [UnsafeCell<T>; SLOT_COUNT],
    /// `(back index) | FRESH_BIT`.
    back: AtomicU8,
}

impl<T> Shared<T> {
    /// Run `f` with a raw pointer to slot `index`.
    ///
    /// Loom only checks an access made inside its closure, so every slot access
    /// goes through here. Under `std` this is a plain `UnsafeCell::get`.
    #[inline]
    fn with_slot<R>(&self, index: usize, f: impl FnOnce(*mut T) -> R) -> R {
        #[cfg(loom)]
        {
            self.slots[index].with_mut(f)
        }
        #[cfg(not(loom))]
        {
            f(self.slots[index].get())
        }
    }
}

// SAFETY: `Shared<T>` holds its values by value in `UnsafeCell`s and an
// `AtomicU8`, with no thread-affine state. Moving the whole value to another
// thread moves each `T` with it, which is sound exactly when `T: Send`. The
// only handles to a `Shared` are the `Producer` and `Consumer` created in
// `triple_buffer`, so no other owner exists.
unsafe impl<T: Send> Send for Shared<T> {}

// SAFETY: sharing `&Shared<T>` lets the producer and consumer threads reach
// the slots at the same time, which is sound because no slot is ever accessed
// by both sides at once. The producer touches only its `write` index and the
// consumer only its `read` index. An index passes between them only through a
// swap on `back`: the outgoing side's accesses happen before its `AcqRel` swap,
// and the incoming side's accesses happen after its `AcqRel` swap, so the
// accesses are ordered by happens-before. The bound is `T: Send`, not
// `T: Sync`, because `T` is never shared by reference across threads: values
// are moved in by `write`, moved out again as the previous value, and used
// through `&mut` by the consumer, which needs only `Send`.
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
        // SAFETY: `slot` is the producer's write index, which is neither the
        // consumer's `read` index nor the index in `back`, so no other thread
        // can access this slot. The consumer reaches it only after the swap
        // below moves the index into `back` and the consumer's next swap
        // takes it. That swap is `AcqRel`, so this write happens-before any
        // consumer access to the slot. `ptr::replace` reads and writes within
        // the slot, so the pointer is valid and aligned for `T`.
        let old = self
            .shared
            .with_slot(slot, |ptr| unsafe { std::ptr::replace(ptr, value) });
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
        // Adopt a fresh publication. The `AcqRel` swap makes the producer's
        // write visible and returns this side's old slot to the producer. Use
        // the swap's result, not the earlier load: only this side clears
        // `FRESH_BIT`, so the swap always returns a fresh index.
        let state = self.shared.back.load(Ordering::Acquire);
        if state & FRESH_BIT != 0 {
            let previous = self.shared.back.swap(self.read, Ordering::AcqRel);
            self.read = previous & INDEX_MASK;
        }
        let slot = self.read as usize;
        // SAFETY: `slot` is the consumer's read index, which is neither the
        // producer's `write` index nor the index in `back`, so the producer
        // cannot access it while the returned borrow lives. The borrow is tied
        // to `&mut self`, so the consumer cannot call `read` again while it is
        // alive. Every write to this slot happened before the `AcqRel` swap
        // that handed it over, so the reference observes only complete values.
        self.shared.with_slot(slot, |ptr| unsafe { &mut *ptr })
    }
}

#[cfg(all(test, not(loom)))]
mod tests {
    use super::*;

    /// Publishes this many values in the contention test. Miri is far slower
    /// than native code, so it runs a shorter sequence.
    const CONTENTION_PUBLISHED: u32 = if cfg!(miri) { 200 } else { 10_000 };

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
        let published = CONTENTION_PUBLISHED;

        let (mut producer, mut consumer) = triple_buffer(0_u32);
        let writer = std::thread::spawn(move || {
            for value in 1..=published {
                producer.write(value);
            }
        });

        let mut last = 0;
        let mut history = Vec::new();
        while last < published {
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
        assert_eq!(last, published);
    }
}

#[cfg(all(test, loom))]
mod loom_tests {
    use super::*;
    use loom::thread;

    /// A value whose halves must agree. A read that sees a half-written or
    /// mixed value breaks the check.
    #[derive(Clone, Copy, Debug, PartialEq)]
    struct Pair(u32, u32);

    fn pair(value: u32) -> Pair {
        Pair(value, value ^ 0xA5A5_A5A5)
    }

    fn assert_complete(value: Pair) {
        assert_eq!(
            value.1,
            value.0 ^ 0xA5A5_A5A5,
            "read a partly written value"
        );
    }

    /// Producer publishes `1..=3` on one loom thread. Consumer reads twice on
    /// a second loom thread, then hands itself back to the main thread, which
    /// checks the newest value survived. Loom explores every interleaving of
    /// the slot swaps and accesses, with a preemption bound of 2 to keep the
    /// run short.
    ///
    /// Checked per interleaving:
    /// * every value the consumer reads is a complete `pair(n)`;
    /// * the consumer sees values in publication order, never backwards;
    /// * after the producer has stopped (joined), the next read is the newest
    ///   value, so nothing is lost;
    /// * no slot is accessed by both sides at once: an unsynchronised access
    ///   to a loom `UnsafeCell` is reported as a data race.
    #[test]
    fn handoff_is_complete_ordered_and_keeps_the_newest_value() {
        let mut builder = loom::model::Builder::new();
        builder.preemption_bound = Some(2);
        builder.check(|| {
            let (mut producer, mut consumer) = triple_buffer(pair(0));

            let writer = thread::spawn(move || {
                for value in 1..=3 {
                    producer.write(pair(value));
                }
            });

            let reader = thread::spawn(move || {
                let mut last = 0;
                for _ in 0..2 {
                    let value = *consumer.read();
                    assert_complete(value);
                    assert!(value.0 >= last, "went backwards: {last} then {}", value.0);
                    last = value.0;
                }
                consumer
            });

            writer.join().expect("writer finishes");
            let mut consumer = reader.join().expect("reader finishes");

            let newest = *consumer.read();
            assert_complete(newest);
            assert_eq!(newest, pair(3), "the newest published value was lost");
        });
    }
}
