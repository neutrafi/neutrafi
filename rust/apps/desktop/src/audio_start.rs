//! A start of live audio that is under way, and what others may do meanwhile.
//!
//! The first start on macOS waits inside Core Audio until the user answers
//! whether Neutrafi may record system audio. Until then Core Audio answers no
//! other call of this app, so everyone who reads or changes a device waits too.
//! No lock of ours is held then. So the command line and the phone ask here
//! before they touch a device.
//!
//! A measurement keeps live audio from starting while its sound plays.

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

static TEST_SOUNDS: Mutex<TestSounds> = Mutex::new(TestSounds {
    playing: 0,
    asked: None,
});

/// The sounds a measurement plays: sweeps, level checks and locating clicks,
/// for a wired mic, the phone and the hardware check.
struct TestSounds {
    playing: usize,
    /// What the user or an output change asked for meanwhile: live audio, or none.
    asked: Option<bool>,
}

impl TestSounds {
    fn ask(&mut self, start: bool) {
        if self.playing > 0 {
            self.asked = Some(start);
        }
    }

    /// Whether live audio must run now, after the last sound.
    fn end(&mut self, ran_before: bool, switch_on: bool) -> bool {
        self.playing = self.playing.saturating_sub(1);
        let asked = if self.playing == 0 {
            self.asked.take()
        } else {
            None
        };
        match asked {
            None => ran_before,
            Some(true) => ran_before || switch_on,
            Some(false) => false,
        }
    }

    /// Live audio that runs may start again: a check plays through it.
    fn refuse_start(&mut self, session_exists: bool) -> Result<(), CommandError> {
        if self.playing == 0 || session_exists {
            return Ok(());
        }
        self.ask(true);
        Err(CommandError::new(
            "audio.measuring",
            "A measurement is running. System audio stays off until it ends.",
        ))
    }
}

fn test_sounds() -> MutexGuard<'static, TestSounds> {
    TEST_SOUNDS.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Call before a measurement stops live audio and plays. Each call needs one
/// `test_sound_ended`.
pub(crate) fn test_sound_begins() {
    test_sounds().playing += 1;
}

/// Whether live audio must start now: it ran before the sound, or a start was
/// refused meanwhile and the main switch is on.
pub(crate) fn test_sound_ended(ran_before: bool, switch_on: bool) -> bool {
    test_sounds().end(ran_before, switch_on)
}

/// Fails while a measurement plays and no session exists. The start is not
/// lost: `test_sound_ended` asks for it.
pub(crate) fn refuse_in_a_measurement(session_exists: bool) -> Result<(), CommandError> {
    test_sounds().refuse_start(session_exists)
}

/// The user stopped live audio, so a measurement must not bring it back.
pub(crate) fn stopped() {
    test_sounds().ask(false);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_start_during_a_measurement_waits_for_its_end() {
        let quiet = || TestSounds {
            playing: 1,
            asked: None,
        };
        let mut sounds = quiet();
        let refused = sounds.refuse_start(false).unwrap_err();
        assert_eq!(refused.code, "audio.measuring");
        assert!(sounds.end(false, true), "starts once the sound is over");
        assert!(sounds.refuse_start(false).is_ok());
        sounds.playing = 1;
        assert!(!sounds.end(false, true), "and only once");

        let mut sounds = quiet();
        assert!(sounds.refuse_start(false).is_err());
        assert!(!sounds.end(false, false), "the switch went off again");

        assert!(!quiet().end(false, true), "nobody asked for audio");
        assert!(quiet().end(true, false), "it ran before");
        assert!(quiet().refuse_start(true).is_ok(), "a check needs it");

        let mut sounds = quiet();
        assert!(sounds.refuse_start(false).is_err());
        sounds.ask(false);
        assert!(!sounds.end(true, true), "the user stopped it");

        let mut sounds = quiet();
        sounds.playing = 2;
        assert!(sounds.refuse_start(false).is_err());
        assert!(!sounds.end(false, true), "another sound still plays");
        assert!(sounds.end(false, true));
    }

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
