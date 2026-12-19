//! Deterministic shoebox room simulation with the Allen & Berkley image-source
//! method.
//!
//! Each wall has an energy absorption coefficient `alpha` in `[0, 1)`. The
//! corresponding pressure reflection coefficient is `sqrt(1 - alpha)`, and an
//! image source accumulates one factor per reflection. Image positions follow
//! Allen & Berkley (JASA 65(4), 1979), including the mirrored source for odd
//! image indices. Fractional propagation delays use four-point cubic Lagrange
//! interpolation, so the simulated response is not quantised to whole samples.
//!
//! The model is deliberately simple and honest:
//!
//! * no air absorption, no scattering and no diffraction;
//! * a point source and an omnidirectional receiver;
//! * the tail is truncated at `max_seconds` (default `1.2 * estimated RT60`);
//! * a large/low-absorption room can exceed the image budget, which is an
//!   error rather than a silent partial tail.
//!
//! Within those limits the simulator is deterministic and gives known direct
//! delays, axial modes and a Schroeder decay that tracks the requested RT60.
//! [`ShoeboxRoom::with_rt60`] picks a uniform absorption from an Eyring-style
//! exponential relation calibrated against the measured Schroeder decay of the
//! image-source field (see the constructor docs).
use crate::fft;

/// Speed of sound used by the simulator and mode helpers, in m/s.
pub const SPEED_OF_SOUND_M_S: f64 = 343.0;

/// Errors from synthetic-room construction and rendering.
#[derive(Clone, Debug, PartialEq, thiserror::Error)]
pub enum RoomError {
    #[error("invalid room {name} {value} m (must be 0.1..100 m)")]
    InvalidDimension { name: &'static str, value: f64 },
    #[error("invalid wall absorption {name} {value} (must be 0..0.999)")]
    InvalidAbsorption { name: &'static str, value: f64 },
    #[error("invalid position {name} {point:?} (must be strictly inside the room)")]
    InvalidPosition { name: &'static str, point: Vec3 },
    #[error("source and receiver must not be the same point")]
    SameSourceAndReceiver,
    #[error("sample rate must be between 8000 and 384000 Hz (got {0})")]
    InvalidSampleRate(u32),
    #[error("invalid speed of sound {0} m/s")]
    InvalidSpeedOfSound(f64),
    #[error("invalid RT60 target {0} s")]
    InvalidRt60(f64),
    #[error("invalid tail length {0} s")]
    InvalidTail(f64),
    #[error("invalid maximum image order {0} (must be 1..1024)")]
    InvalidMaxOrder(usize),
    #[error(
        "image order {needed} exceeds the limit {limit} (increase max_order or reduce max_seconds)"
    )]
    OrderExceeded { needed: usize, limit: usize },
    #[error("image-source candidate count {candidates} exceeds the limit {limit}")]
    TooManyImages { candidates: usize, limit: usize },
    #[error("sweep excitation must not be empty")]
    EmptyExcitation,
    #[error("sweep excitation contains a non-finite value")]
    NonFiniteExcitation,
    #[error("invalid SNR {0} dB (must be -40..160 dB)")]
    InvalidSnr(f64),
    #[error("the simulated impulse response is empty")]
    EmptyImpulse,
    #[error("{0}")]
    Fft(#[from] fft::FftError),
}

mod absorption;
mod geometry;
mod noise;
mod shoebox;
#[cfg(test)]
mod tests;

pub use absorption::WallAbsorption;
pub use geometry::{ShoeboxDimensions, Vec3};
pub use noise::{add_white_noise, NoiseSpec};
pub use shoebox::ShoeboxRoom;
