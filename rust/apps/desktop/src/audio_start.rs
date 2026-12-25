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
use tauri::async_runtime::Mutex as AsyncMutex;
use tauri::{AppHandle, Emitter};

/// A start that takes longer than this waits for the user.
const QUICK: Duration = Duration::from_secs(2);

pub(crate) const WAITING: &str = "Waiting for permission: macOS asks if Neutrafi may record system audio. Answer it on the screen.";

pub(crate) const NOT_RUNNING: &str = "System audio is not running.";

pub(crate) const MEASUREMENT_RUNS: &str =
    "A measurement is running. System audio stays off until it ends.";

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

static GATE: Gate = Gate {
    starting: AsyncMutex::const_new(()),
    sounds: Mutex::new(TestSounds {
        playing: 0,
        asked: None,
    }),
};

/// Keeps starts of live audio apart from each other and from test sounds.
struct Gate {
    /// Held for a whole start.
    starting: AsyncMutex<()>,
    sounds: Mutex<TestSounds>,
}

impl Gate {
    fn sounds(&self) -> MutexGuard<'_, TestSounds> {
        self.sounds.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn sound_begins<T>(&self, stop: impl FnOnce() -> T) -> T {
        self.sounds().playing += 1;
        let _no_start = self.starting.blocking_lock();
        stop()
    }

    /// `resume` runs after the last sound only, and under the lock: the `stop` of
    /// a sound that begins meanwhile comes after it.
    fn sound_ends(&self, ran_before: bool, needed: bool, resume: impl FnOnce()) -> bool {
        let mut sounds = self.sounds();
        let start = sounds.end(ran_before, needed);
        if sounds.playing == 0 {
            resume();
        }
        start
    }
}

/// The sounds a measurement plays: sweeps, level checks and locating clicks,
/// for a wired mic, the phone and the hardware check. A check of the saved
/// Correction is not one of them: it needs live audio.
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
    fn end(&mut self, ran_before: bool, needed: bool) -> bool {
        self.playing = self.playing.saturating_sub(1);
        let asked = if self.playing == 0 {
            self.asked.take()
        } else {
            None
        };
        match asked {
            None => ran_before,
            Some(true) => ran_before || needed,
            Some(false) => false,
        }
    }

    fn refuse_start(&mut self) -> Result<(), CommandError> {
        if self.playing == 0 {
            return Ok(());
        }
        self.ask(true);
        Err(CommandError::new(MEASURING, MEASUREMENT_RUNS))
    }
}

/// The error code of a start that waits for the end of a test sound.
pub(crate) const MEASURING: &str = "audio.measuring";

/// Lock this for a whole start. A second start would fail and detach the
/// running session from its controls: turning Neutrafi on while it is
/// out of the audio path starts audio from the switch and from `bit_perfect`.
pub(crate) fn one_at_a_time() -> &'static AsyncMutex<()> {
    &GATE.starting
}

/// Call before a measurement plays. `stop` stops live audio. It runs after a
/// start under way, and no start goes through from then on. Each call needs one
/// `test_sound_ended`. Blocks, so never call it in async code.
pub(crate) fn test_sound_begins<T>(stop: impl FnOnce() -> T) -> T {
    GATE.sound_begins(stop)
}

/// Whether live audio must start now: it ran before the sound, or a start was
/// refused meanwhile and the sound still needs Neutrafi. `resume` undoes what the
/// sounds changed, once none plays.
pub(crate) fn test_sound_ended(ran_before: bool, needed: bool, resume: impl FnOnce()) -> bool {
    GATE.sound_ends(ran_before, needed, resume)
}

/// Whether a measurement plays now.
pub(crate) fn test_sound_plays() -> bool {
    GATE.sounds().playing > 0
}

/// Fails while a measurement plays. The start is not lost: `test_sound_ended`
/// asks for it.
pub(crate) fn refuse_in_a_measurement() -> Result<(), CommandError> {
    GATE.sounds().refuse_start()
}

/// The user stopped live audio, so a measurement must not bring it back.
pub(crate) fn stopped() {
    GATE.sounds().ask(false);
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
        assert_eq!(sounds.refuse_start().unwrap_err().code, MEASURING);
        assert!(sounds.end(false, true), "starts once the sound is over");
        assert!(sounds.refuse_start().is_ok());
        sounds.playing = 1;
        assert!(!sounds.end(false, true), "and only once");

        let mut sounds = quiet();
        assert!(sounds.refuse_start().is_err());
        assert!(!sounds.end(false, false), "the switch went off again");

        assert!(!quiet().end(false, true), "nobody asked for audio");
        assert!(quiet().end(true, false), "it ran before");

        let mut sounds = quiet();
        assert!(sounds.refuse_start().is_err());
        sounds.ask(false);
        assert!(!sounds.end(true, true), "the user stopped it");

        let mut sounds = quiet();
        sounds.playing = 2;
        assert!(sounds.refuse_start().is_err());
        assert!(!sounds.end(false, true), "another sound still plays");
        assert!(sounds.end(false, true));
    }

    fn silent() -> Gate {
        Gate {
            starting: AsyncMutex::const_new(()),
            sounds: Mutex::new(TestSounds {
                playing: 0,
                asked: None,
            }),
        }
    }

    #[test]
    fn correction_comes_back_after_the_last_of_two_sounds() {
        let gate = silent();
        let corrected = std::cell::Cell::new(true);
        for _ in 0..2 {
            gate.sound_begins(|| corrected.set(false));
        }
        gate.sound_ends(true, true, || corrected.set(true));
        assert!(!corrected.get(), "the second sound still plays");
        gate.sound_ends(true, true, || corrected.set(true));
        assert!(corrected.get());
    }

    #[test]
    fn a_start_under_way_does_not_outlive_the_start_of_a_sound() {
        let gate = silent();
        let session = Mutex::new(None);
        std::thread::scope(|threads| {
            let start = gate.starting.blocking_lock();
            let (gate, session) = (&gate, &session);
            let sound = threads.spawn(|| gate.sound_begins(|| session.lock().unwrap().take()));
            while gate.sounds().playing == 0 {
                std::thread::yield_now();
            }
            assert!(!sound.is_finished(), "the sound waits for the start");
            *session.lock().unwrap() = Some("session");
            drop(start);
            assert_eq!(sound.join().unwrap(), Some("session"), "stopped before it");
        });
        assert!(gate.sounds().refuse_start().is_err(), "nor a later start");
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
