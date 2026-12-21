//! Audio dropout counters since launch, for the desktop Diagnostics page.
//!
//! - underruns: a playback block had fewer input bytes than its output buffer
//!   needed, including a completely empty input.
//! - panics: a processor panic caught by the render callback.
//!
//! There is no overload count: PipeWire's stream API in pipewire-rs 0.10 does
//! not expose an xrun or processor-overload count to a stream.
//!
//! Each counter is a relaxed `fetch_add` of an `AtomicU64` on the data path;
//! reading happens on the control side.

use std::sync::atomic::{AtomicU64, Ordering};

static UNDERRUNS: AtomicU64 = AtomicU64::new(0);
static PANICS: AtomicU64 = AtomicU64::new(0);

/// Dropout counts since the process started.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct DropoutCounts {
    pub underruns: u64,
    pub panics: u64,
}

/// Reads the current counts. Control side only; the reads are relaxed, so the
/// two values are not a single consistent instant.
pub fn dropout_snapshot() -> DropoutCounts {
    DropoutCounts {
        underruns: UNDERRUNS.load(Ordering::Relaxed),
        panics: PANICS.load(Ordering::Relaxed),
    }
}

pub(crate) fn note_underrun() {
    UNDERRUNS.fetch_add(1, Ordering::Relaxed);
}

pub(crate) fn note_panic() {
    PANICS.fetch_add(1, Ordering::Relaxed);
}

#[cfg(test)]
mod tests;
