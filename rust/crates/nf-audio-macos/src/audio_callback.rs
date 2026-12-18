//! Marks the thread that is currently inside a Core Audio callback, so the
//! desktop panic hook can defer its slow work (symbolizing, file write,
//! logging) off the audio thread.
//!
//! The flag is a const-initialized thread-local `Cell<bool>`: reading and
//! writing it neither allocates nor locks. One exception: dyld allocates a
//! thread's thread-local storage on its first access, so the first callback on
//! each new Core Audio thread allocates once. REALTIME_AUDIO.md records it.

use std::cell::Cell;

thread_local! {
    static IN_AUDIO_CALLBACK: Cell<bool> = const { Cell::new(false) };
}

/// True while the current thread runs inside an audio callback body guarded
/// by this crate. Always false on any other thread.
pub fn in_audio_callback() -> bool {
    IN_AUDIO_CALLBACK.with(Cell::get)
}

/// Sets the flag for its lifetime and restores the previous value on drop.
/// Drop runs during unwinding too, so a panic cannot leave the flag set.
pub(crate) struct AudioCallbackGuard {
    previous: bool,
}

impl AudioCallbackGuard {
    pub(crate) fn enter() -> Self {
        let previous = IN_AUDIO_CALLBACK.with(|flag| flag.replace(true));
        Self { previous }
    }
}

impl Drop for AudioCallbackGuard {
    fn drop(&mut self) {
        IN_AUDIO_CALLBACK.with(|flag| flag.set(self.previous));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_alloc::assert_no_alloc;
    use std::panic::{catch_unwind, AssertUnwindSafe};

    #[test]
    fn flag_is_false_by_default_and_follows_the_guard() {
        std::thread::spawn(|| {
            assert!(!in_audio_callback());
            let guard = AudioCallbackGuard::enter();
            assert!(in_audio_callback());
            drop(guard);
            assert!(!in_audio_callback());
        })
        .join()
        .expect("thread");
    }

    #[test]
    fn flag_is_restored_after_a_panic_unwinds_through_the_guard() {
        std::thread::spawn(|| {
            let outcome = catch_unwind(AssertUnwindSafe(|| {
                let _guard = AudioCallbackGuard::enter();
                assert!(in_audio_callback());
                panic!("callback failed");
            }));
            assert!(outcome.is_err());
            assert!(!in_audio_callback());
        })
        .join()
        .expect("thread");
    }

    #[test]
    fn nested_guards_restore_the_outer_value() {
        std::thread::spawn(|| {
            let outer = AudioCallbackGuard::enter();
            {
                let _inner = AudioCallbackGuard::enter();
                assert!(in_audio_callback());
            }
            assert!(in_audio_callback());
            drop(outer);
            assert!(!in_audio_callback());
        })
        .join()
        .expect("thread");
    }

    #[test]
    fn entering_and_leaving_the_guard_does_not_allocate() {
        std::thread::spawn(|| {
            assert_no_alloc(|| {
                let guard = AudioCallbackGuard::enter();
                assert!(in_audio_callback());
                drop(guard);
            });
            assert!(!in_audio_callback());
        })
        .join()
        .expect("thread");
    }
}
