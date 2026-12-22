use super::{AppHandle, CorrectionSettings, Emitter, Serialize};

/// The hand-off types live in `nf-live`; the desktop keeps their old paths.
pub use nf_live::{CorrectionRuntime, EqPacket};

/// Tauri event emitted whenever the live Correction stage changes.
///
/// The desktop UI and the remote phone both drive the same
/// [`CorrectionControl`]; this event is the single refresh signal for the
/// desktop window.
pub const CORRECTION_EVENT: &str = "correction://changed";

/// Publish a snapshot to any listening desktop window.
pub fn emit_correction(app: &AppHandle, snapshot: &CorrectionSnapshot) {
    let _ = app.emit(CORRECTION_EVENT, snapshot);
    crate::tray::sync(app, snapshot);
    crate::bit_perfect::sync(app);
}

/// UI/diagnostics view of the Correction stage.
#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CorrectionSnapshot {
    pub settings: CorrectionSettings,
    pub bypassed: bool,
    /// Whether the target and the user's EQ are in the sound: not while
    /// Correction is off, and not during a bypass. Compare keeps both on both
    /// sides.
    pub eq_heard: bool,
    /// Whether the EQ that plays has a filter or a preamp to apply. A flat EQ
    /// changes nothing, heard or not.
    pub eq_active: bool,
    /// Whether the output's preference target has a filter to apply. Never with
    /// a room correction, which is designed to a target of its own.
    pub target_active: bool,
    /// Listen-step loudness offset in dB, folded into one branch gain so both
    /// Compare branches play at matched loudness. 0 when the step is closed.
    pub compare_offset_db: f32,
    /// Automatic attenuation of the sound heard now, in dB (<= 0): 0 while
    /// Correction is off, the correction preamp during a bypass, otherwise the
    /// preamp plus the whole-chain headroom of the branch that plays.
    pub headroom_db: f32,
    pub preamp_db: f32,
    pub peak_gain_db: f32,
    pub peak_frequency_hz: f32,
    pub stage_count: usize,
    pub sample_rate: u32,
    /// Applied "Align arrival times" delay, (left, right) in milliseconds.
    pub channel_delay_ms: [f32; 2],
    /// The output all of this belongs to: the one that plays, by device uid or
    /// group id. `None` before the first one.
    pub output: Option<String>,
    /// Why the correction of that output is left out of the sound, if it is.
    pub correction_error: Option<String>,
}

/// Result of [`CorrectionControl::bypass_crossfade_selftest`].
#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CrossfadeSelfTest {
    /// True when the bypass path settled inside the crossfade window.
    pub completed: bool,
    /// Time from the bypass switch until the output stayed on the reference.
    pub settle_ms: f64,
    /// Largest absolute error after the switch, in full-scale units.
    pub max_error: f64,
}

/// Absolute tolerance used to decide the bypass path has settled.
pub(crate) const CROSSFADE_TOLERANCE: f64 = 1e-4;
