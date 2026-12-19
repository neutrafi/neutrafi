//! Locating the measurement mic by sound.
//!
//! The desktop plays short band-limited clicks from each speaker; the arrival
//! time of each click gives the distance to that speaker. Positions found here
//! only guide the user. They never weight or select measurements.

mod click;
mod drift;
mod geometry;
mod stillness;
#[cfg(test)]
mod tests;
mod tracker;

pub use click::{
    click, click_range_m, detect_arrival, grille_latency_samples, samples_to_metres, Arrival,
    Click, ClickBand,
};
pub use drift::DriftEstimator;
pub use geometry::{solve_two_ranges, Fix, PairGeometry, MAX_RANGE_RESIDUAL_M};
pub use stillness::{StillnessConfig, StillnessDetector};
pub use tracker::{TrackState, Tracker, TrackerConfig, TrackingState};
