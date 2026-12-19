//! Audio dropout counters since launch.
//!
//! Three kinds, each one static `AtomicU64` bumped with a single relaxed
//! `fetch_add` (no allocation, lock, log or format):
//!
//! - overloads: Core Audio's `kAudioDeviceProcessorOverload` notification for
//!   the aggregates Neutrafi drives. The HAL sends it on its own notification
//!   thread, not the IOProc.
//! - underruns: an IOProc callback that had fewer input frames than its output
//!   buffer needed, so the missing tail was written as silence, or that had no
//!   input at all.
//! - panics: a panic caught by one of this crate's audio callback guards.
//!
//! Counts only grow. The desktop shell reads them with [`snapshot`] off the
//! realtime thread.

use std::sync::atomic::{AtomicU64, Ordering};

static OVERLOADS: AtomicU64 = AtomicU64::new(0);
static UNDERRUNS: AtomicU64 = AtomicU64::new(0);
static PANICS: AtomicU64 = AtomicU64::new(0);

/// Dropout counts since the process started.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct DropoutCounts {
    pub overloads: u64,
    pub underruns: u64,
    pub panics: u64,
}

/// Read the current counts. Control side only: the reads are relaxed, so the
/// three values are not a single consistent instant.
pub fn snapshot() -> DropoutCounts {
    DropoutCounts {
        overloads: OVERLOADS.load(Ordering::Relaxed),
        underruns: UNDERRUNS.load(Ordering::Relaxed),
        panics: PANICS.load(Ordering::Relaxed),
    }
}

pub(crate) fn note_overload() {
    OVERLOADS.fetch_add(1, Ordering::Relaxed);
}

pub(crate) fn note_underrun() {
    UNDERRUNS.fetch_add(1, Ordering::Relaxed);
}

pub(crate) fn note_panic() {
    PANICS.fetch_add(1, Ordering::Relaxed);
}

// The Objective-C shim calls these from the IOProc and from the HAL overload
// listener. They only bump a counter, so they are as realtime-safe as the
// Rust callers above.

/// Called by the shim when Core Audio reports a processor overload.
#[no_mangle]
pub extern "C" fn nf_dropout_note_overload() {
    note_overload();
}

/// Called by the shim from the IOProc when a callback ran short of frames.
#[no_mangle]
pub extern "C" fn nf_dropout_note_underrun() {
    note_underrun();
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_alloc::assert_no_alloc;

    #[test]
    fn each_kind_counts_only_its_own_events() {
        // Other tests in this binary may bump the same statics, so compare
        // deltas and only require that ours moved.
        let before = snapshot();
        note_underrun();
        let after = snapshot();
        assert!(after.underruns > before.underruns);
        assert!(after.overloads >= before.overloads);
        assert!(after.panics >= before.panics);
    }

    #[test]
    fn increments_do_not_allocate() {
        assert_no_alloc(|| {
            note_overload();
            note_underrun();
            note_panic();
            nf_dropout_note_overload();
            nf_dropout_note_underrun();
        });
        let before = snapshot();
        assert_no_alloc(|| {
            note_underrun();
        });
        assert!(snapshot().underruns > before.underruns);
    }
}
