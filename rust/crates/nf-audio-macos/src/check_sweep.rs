//! A check sweep plays through the live Correction. The live tap leaves out the
//! sound of Neutrafi itself, so a sweep played on the output would miss the
//! Correction. The live callback takes the sweep as its input instead, and the
//! callback of the measurement stays silent and only marks the start.

use std::ptr::null_mut;
use std::sync::atomic::{AtomicBool, AtomicPtr, AtomicUsize, Ordering};
use std::time::Duration;

pub(crate) static CHECK: CheckSweep = CheckSweep::new();

/// Whether the sweeps from here on check the live Correction.
pub fn play_sweeps_through_live(on: bool) {
    CHECK.wanted.store(on, Ordering::Release);
}

pub(crate) struct CheckSweep {
    wanted: AtomicBool,
    /// Null without a sweep. Set last, after the fields below.
    samples: AtomicPtr<f32>,
    frames: AtomicUsize,
    /// Whether left and right play the sweep.
    sides: [AtomicBool; 2],
    started: AtomicBool,
    position: AtomicUsize,
    /// The live callback may hold `samples`.
    reading: AtomicBool,
}

impl CheckSweep {
    const fn new() -> Self {
        Self {
            wanted: AtomicBool::new(false),
            samples: AtomicPtr::new(null_mut()),
            frames: AtomicUsize::new(0),
            sides: [const { AtomicBool::new(false) }; 2],
            started: AtomicBool::new(false),
            position: AtomicUsize::new(0),
            reading: AtomicBool::new(false),
        }
    }

    /// Give the sweep to live audio when it is a check. It then starts with the
    /// first callback of the measurement.
    ///
    /// # Safety
    /// `samples` must stay valid and unchanged until `clear_after` returns.
    pub(crate) unsafe fn offer(&self, samples: &[f32], route: &[u16]) {
        if !self.wanted.load(Ordering::Acquire) {
            return;
        }
        self.clear();
        for (side, plays) in (0_u16..).zip(&self.sides) {
            plays.store(route.contains(&side), Ordering::Relaxed);
        }
        self.frames.store(samples.len(), Ordering::Relaxed);
        self.position.store(0, Ordering::Relaxed);
        self.started.store(false, Ordering::Relaxed);
        self.samples
            .store(samples.as_ptr().cast_mut(), Ordering::SeqCst);
    }

    /// End the callback of the measurement with `stop`, then take the sweep back.
    /// Without the sweep that callback plays it by itself, past the Correction,
    /// so it must run no more.
    pub(crate) fn clear_after(&self, stop: impl FnOnce()) {
        stop();
        self.clear();
    }

    /// Take the sweep back. The live callback has let go of it on return.
    fn clear(&self) {
        self.samples.store(null_mut(), Ordering::SeqCst);
        while self.reading.load(Ordering::SeqCst) {
            std::thread::sleep(Duration::from_micros(200));
        }
    }

    /// Realtime: the callback of the measurement runs. True when live audio
    /// plays the sweep, so that callback stays silent.
    pub(crate) fn start(&self) -> bool {
        let offered = !self.samples.load(Ordering::Acquire).is_null();
        if offered {
            self.started.store(true, Ordering::Release);
        }
        offered
    }

    /// Realtime: put the next frames of a started sweep in place of the live
    /// stereo `input`, so no app sounds into the check.
    pub(crate) fn replace(&self, input: &mut [f32]) {
        if self.samples.load(Ordering::Acquire).is_null() {
            return;
        }
        // `clear` empties `samples` first and then waits for `reading`. Both
        // sides are SeqCst, so either it sees this flag or this sees null.
        self.reading.store(true, Ordering::SeqCst);
        let samples = self.samples.load(Ordering::SeqCst);
        if !samples.is_null() && self.started.load(Ordering::Acquire) {
            // SAFETY: `offer` stored the pointer and the length of one slice, which its caller
            // keeps until `clear` returns, and `clear` waits for `reading`.
            let sweep =
                unsafe { std::slice::from_raw_parts(samples, self.frames.load(Ordering::Relaxed)) };
            let from = self.position.load(Ordering::Relaxed);
            let frames = input.as_chunks_mut::<2>().0;
            let next = from.saturating_add(frames.len());
            for (frame, index) in frames.iter_mut().zip(from..) {
                let sample = sweep.get(index).copied().unwrap_or(0.0);
                for (out, plays) in frame.iter_mut().zip(&self.sides) {
                    *out = if plays.load(Ordering::Relaxed) {
                        sample
                    } else {
                        0.0
                    };
                }
            }
            self.position.store(next, Ordering::Relaxed);
        }
        self.reading.store(false, Ordering::SeqCst);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_alloc::assert_no_alloc;

    const MUSIC: [f32; 4] = [0.5; 4];

    fn block(check: &CheckSweep) -> [f32; 4] {
        let mut input = MUSIC;
        assert_no_alloc(|| check.replace(&mut input));
        input
    }

    #[test]
    fn live_audio_plays_a_check_sweep_from_its_start_to_silence() {
        let check = CheckSweep::new();
        check.wanted.store(true, Ordering::Release);
        let sweep = [0.1, 0.2, 0.3];
        // SAFETY: `sweep` outlives the `clear` below.
        unsafe { check.offer(&sweep, &[0, 1]) };
        assert_eq!(block(&check), MUSIC, "the measurement does not record yet");
        assert!(check.start(), "the measurement stays silent");
        assert_eq!(block(&check), [0.1, 0.1, 0.2, 0.2]);
        assert_eq!(block(&check), [0.3, 0.3, 0.0, 0.0]);
        assert_eq!(block(&check), [0.0; 4]);
        check.clear();
        assert_eq!(block(&check), MUSIC);
        assert!(!check.start());
    }

    #[test]
    fn a_cancelled_check_stays_silent_until_its_callback_ends() {
        let check = CheckSweep::new();
        check.wanted.store(true, Ordering::Release);
        let sweep = [0.1, 0.2];
        // SAFETY: `sweep` outlives the `clear_after` below.
        unsafe { check.offer(&sweep, &[0, 1]) };
        assert!(check.start());
        // The last blocks of the measurement run while it stops.
        check.clear_after(|| assert!(check.start(), "the measurement stays silent"));
        assert!(!check.start());
    }

    #[test]
    fn a_check_of_one_side_leaves_the_other_silent() {
        let check = CheckSweep::new();
        check.wanted.store(true, Ordering::Release);
        let sweep = [0.1, 0.2];
        // SAFETY: `sweep` outlives the `clear` below.
        unsafe { check.offer(&sweep, &[1]) };
        check.start();
        assert_eq!(block(&check), [0.0, 0.1, 0.0, 0.2]);
        check.clear();
    }

    #[test]
    fn any_other_sweep_stays_out_of_live_audio() {
        let check = CheckSweep::new();
        // SAFETY: `offer` keeps nothing of a sweep that is not a check.
        unsafe { check.offer(&[0.1], &[0, 1]) };
        assert!(!check.start());
        assert_eq!(block(&check), MUSIC);
    }
}
