//! [`LiveParams`]: everything the live chain plays, as one plain value with no
//! engines, atomics or sample rate. A process that cannot share the built
//! chain (the Windows audio service) gets this value and rebuilds the same
//! chain at its own rate with [`crate::build_live_chain`].

use nf_correction::{CorrectionSettings, NIGHT_STAGES};
use nf_eq::{GlobalEq, ParametricBand};
use serde::{Deserialize, Serialize};

/// Format version of [`LiveParams`]. A reader refuses any other value.
pub const LIVE_PARAMS_VERSION: u32 = 1;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct LiveParams {
    pub version: u32,
    /// False passes sound through unchanged (Neutrafi off, stepped aside, measuring).
    pub process: bool,
    pub correction: CorrectionSettings,
    /// Night shelves for the correction, from `nf_live::night_bands_for`.
    pub night: Option<[ParametricBand; NIGHT_STAGES]>,
    /// Channel alignment in milliseconds, left and right.
    pub channel_delay_ms: [f32; 2],
    /// Hold-to-bypass state of the correction stage.
    pub bypassed: bool,
    /// `safety.autoGain`: whether the branches carry automatic headroom.
    pub auto_headroom: bool,
    /// The user EQ.
    pub eq: GlobalEq,
    /// Listen-step loudness offset folded into the headroom, in dB.
    pub compare_offset_db: f32,
    /// The Check stage, or none while it is idle.
    pub check: Option<CheckParams>,
    /// `safety.limiterCeilingDbfs`.
    pub limiter_ceiling_dbfs: f32,
}

/// An active Check override, already compiled.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct CheckParams {
    /// Emulation curve with its headroom preamp, or none. Fitted at the rate
    /// the producing side runs at, so the consumer must play at that rate.
    pub curve: Option<GlobalEq>,
    /// `out_l = m[0] l + m[1] r`, `out_r = m[2] l + m[3] r`.
    pub matrix: [f32; 4],
    /// Linear gain after the filters.
    pub gain: f32,
}

/// Refuse params written in another format version.
pub fn check_version(params: &LiveParams) -> Result<(), String> {
    if params.version == LIVE_PARAMS_VERSION {
        Ok(())
    } else {
        Err(format!(
            "live params version {} is not version {LIVE_PARAMS_VERSION}",
            params.version
        ))
    }
}
