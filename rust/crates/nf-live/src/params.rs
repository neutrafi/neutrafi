//! [`LiveParams`]: everything the live chain plays, as one plain value with no
//! engines, atomics or sample rate. A process that cannot share the built
//! chain (the Windows audio service) gets this value and rebuilds the same
//! chain at its own rate with [`crate::build_live_chain`].

use crate::Route;
use nf_correction::{CorrectionSettings, NIGHT_STAGES};
use nf_eq::{GlobalEq, ParametricBand};
use serde::{Deserialize, Serialize};

/// Format version of [`LiveParams`]. A reader refuses any other value.
pub const LIVE_PARAMS_VERSION: u32 = 4;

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
    /// Bypass: Correction and EQ are both out, unless `compare` is set.
    pub bypassed: bool,
    /// The bypass takes out the correction only, so the EQ is the same on
    /// both sides of a comparison.
    pub compare: bool,
    /// `safety.autoGain`: whether the branches carry automatic headroom.
    pub auto_headroom: bool,
    /// The filters of the preference target, played ahead of the EQ and bypassed
    /// with it. Empty with a room correction, which is designed to a target.
    pub target: Vec<ParametricBand>,
    /// The user EQ.
    pub eq: GlobalEq,
    /// Listen-step loudness offset folded into the headroom, in dB. Zero while
    /// nothing is compared.
    pub compare_offset_db: f32,
    /// The Check stage, or none while it is idle.
    pub check: Option<CheckParams>,
    /// `safety.limiterCeilingDbfs`.
    pub limiter_ceiling_dbfs: f32,
    /// How the output is used: channels, mode, trim and balance.
    pub route: Route,
}

/// An active Check override as the user set it. The emulation is rate-free:
/// the consumer fits it at its own rate, which adds the level match and headroom.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct CheckParams {
    /// The device curve as defined, before any level match, or none.
    pub curve: Option<GlobalEq>,
    /// `out_l = m[0] l + m[1] r`, `out_r = m[2] l + m[3] r`.
    pub matrix: [f32; 4],
    /// The user's level offset in dB.
    pub offset_db: f32,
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
