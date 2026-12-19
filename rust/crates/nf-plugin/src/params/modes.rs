//! Host-facing enum parameters and their conversions.
#![allow(clippy::wildcard_imports)]

use super::*;

/// Latency modes exposed to the host.
///
/// Only [`LatencyMode::ZeroLatency`] changes processing today. The other two
/// modes are reserved so hosts and sessions can store the user's choice before
/// the corresponding engines land; they currently use the same path. Every
/// mode reports the active correction bank's latency: zero without speaker
/// delay, the fixed windowed-sinc bulk latency with it.
#[derive(Enum, Debug, PartialEq, Eq, Clone, Copy)]
pub enum LatencyMode {
    #[id = "zero"]
    ZeroLatency,
    #[id = "balanced"]
    Balanced,
    #[id = "linear"]
    LinearPhase,
}

impl LatencyMode {
    /// Latency reported to the host for every mode: the active correction
    /// bank's latency in samples (0 without speaker delay, 24 with it).
    pub const fn latency_samples(self, correction_latency_samples: u32) -> u32 {
        let _ = self;
        correction_latency_samples
    }

    pub const fn is_implemented(self) -> bool {
        matches!(self, Self::ZeroLatency)
    }
}

/// L/R solo, as a host enum parameter.
#[derive(Enum, Debug, PartialEq, Eq, Clone, Copy)]
pub enum SoloModeParam {
    #[id = "off"]
    Off,
    #[id = "left"]
    #[name = "Solo left"]
    Left,
    #[id = "right"]
    #[name = "Solo right"]
    Right,
}

impl From<SoloModeParam> for SoloMode {
    fn from(value: SoloModeParam) -> Self {
        match value {
            SoloModeParam::Off => Self::Off,
            SoloModeParam::Left => Self::Left,
            SoloModeParam::Right => Self::Right,
        }
    }
}
