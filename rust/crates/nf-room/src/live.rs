//! Live locating from a click stream: the grille step.
//!
//! Clicks follow a fixed schedule on the playback clock: a left click every
//! period and a right click [`RIGHT_FRACTION`] of a period after it. The
//! uneven spacing tells the two channels apart in a capture that started at an
//! unknown time. While the mic is held at each speaker's grille, the loud
//! clicks give the clock ratio, each channel's loop latency and whether the
//! cables are swapped; the other speaker's quiet clicks give the spacing.
//! Grille latency is used only inside the locator.
//!
//! Use [`crate::locate::ClickBand::B`] clicks and [`click_onset`] timing. In
//! the synthetic living room, the wider envelope of band A lets the reflection
//! off the wall behind a speaker pull the peak by up to 11 samples (8 cm);
//! band B's onset stays within half a sample.

/// Fraction of a period from a left click to the following right click.
pub const RIGHT_FRACTION: f64 = 0.4;
/// Farthest click the locator looks for, in metres.
pub const MAX_RANGE_M: f64 = 10.0;
/// Where a click's onset is timed: this fraction of its first envelope peak,
/// on the rise. Reflections pull the peak but arrive after the rise.
pub const ONSET_FRACTION: f64 = 0.3;
/// Weakest grille click kept, in dB over the median envelope of its stretch.
pub(crate) const MIN_GRILLE_SNR_DB: f64 = 20.0;
/// Weakest live click kept, in dB over the median envelope just before the
/// earliest arrival. In the simulated living room, noise alone peaks 4 to 9 dB
/// over that floor and clicks heard across the seat 18 to 35 dB.
pub(crate) const MIN_LIVE_SNR_DB: f64 = 12.0;
/// Click periods searched for the new phase after the clicks restart.
pub(crate) const ACQUIRE_PERIODS: usize = 4;
/// Largest change in range difference accepted across a pause, in metres.
pub(crate) const MAX_SHIFT_M: f64 = 1.0;

mod grille;
mod locator;
mod signal;
#[cfg(test)]
mod tests;
mod tracking;

pub use grille::{grille_result, grille_spacing_m, loudest_arrivals, ClickSchedule, GrilleResult};
pub use locator::{LiveLocator, LiveUpdate};
pub use signal::click_onset;
use signal::{circular_phase, envelope, live_snr_db, steady_clicks};
pub use tracking::{LiveTracking, TrackingEvent, HOLD_PERIODS};
