//! A start of live audio that is under way, and what others may do meanwhile.
//!
//! The first start on macOS waits inside Core Audio until the user answers
//! whether Neutrafi may record system audio. Until then Core Audio answers no
//! other call of this app, so everyone who reads or changes a device waits too.
//! No lock of ours is held then. So the command line and the phone ask here
//! before they touch a device.
#![cfg_attr(windows, allow(dead_code))] // No live engine starts there yet.

use crate::CommandError;
use std::sync::{Condvar, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};
use tauri::{AppHandle, Emitter};

/// A start that takes longer than this waits for the user.
const QUICK: Duration = Duration::from_secs(2);

pub(crate) const WAITING: &str = "Waiting for permission: macOS asks if Neutrafi may record system audio. Answer it on the screen.";

static STARTS: Starts = Starts {
    since: Mutex::new(None),
    ended: Condvar::new(),
};

struct Starts {
    since: Mutex<Option<Instant>>,
    ended: Condvar,
}

/// Held while the engine starts.
pub(crate) struct Starting(&'static Starts);

impl Drop for Starting {
    fn drop(&mut self) {
        *self.0.since() = None;
        self.0.ended.notify_all();
    }
}

impl Starts {
    fn since(&self) -> MutexGuard<'_, Option<Instant>> {
        self.since.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Wait for a start to end, but only while it is younger than `quick`.
    /// False when it goes on.
    fn settle(&self, quick: Duration) -> bool {
        let mut since = self.since();
        while let Some(at) = *since {
            let left = quick.saturating_sub(at.elapsed());
            if left.is_zero() {
                return false;
            }
            since = self
                .ended
                .wait_timeout(since, left)
                .unwrap_or_else(PoisonError::into_inner)
                .0;
        }
        true
    }
}

/// Mark that the engine starts now, until the result is dropped.
pub(crate) fn begin(app: &AppHandle) -> Starting {
    *STARTS.since() = Some(Instant::now());
    let _ = app.emit(crate::tray::AUDIO_EVENT, ());
    Starting(&STARTS)
}

/// What the start under way does now, or `None` without one.
pub(crate) fn message() -> Option<&'static str> {
    let since = (*STARTS.since())?;
    Some(if cfg!(target_os = "macos") && since.elapsed() >= QUICK {
        WAITING
    } else {
        "System audio is starting."
    })
}

/// Call before reading or changing a device for the command line or the phone.
/// Fails while macOS waits for the user. Blocks at most for a quick start.
pub(crate) fn devices_ready() -> Result<(), CommandError> {
    if !cfg!(target_os = "macos") || STARTS.settle(QUICK) {
        Ok(())
    } else {
        Err(CommandError::new("audio.permission", WAITING))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn others_wait_for_a_quick_start_only() {
        let starts: &'static Starts = Box::leak(Box::new(Starts {
            since: Mutex::new(None),
            ended: Condvar::new(),
        }));
        assert!(starts.settle(Duration::ZERO), "nothing starts");

        *starts.since() = Some(Instant::now());
        let guard = Starting(starts);
        assert!(!starts.settle(Duration::ZERO), "macOS waits for the user");

        let quick = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(20));
            drop(guard);
        });
        assert!(starts.settle(Duration::from_secs(60)));
        quick.join().unwrap();
        assert!(starts.settle(Duration::ZERO));
    }
}
