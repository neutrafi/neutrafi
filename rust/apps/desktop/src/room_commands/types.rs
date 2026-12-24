//! Wire types for the room commands: analysis, design, mic and save results.

#[allow(clippy::wildcard_imports)]
use super::*;

/// A frequency/magnitude point returned to the UI and stored in the room profile.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RoomPoint {
    pub hz: f64,
    pub db: f64,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RoomDirect {
    pub peak_index: usize,
    pub delay_samples: f64,
    pub onset_index: usize,
    pub peak_db: f64,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RoomRt60 {
    pub t20_s: Option<f64>,
    pub t30_s: Option<f64>,
    pub rt60_s: Option<f64>,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RoomRt60Band {
    pub center_hz: f64,
    pub t20_s: Option<f64>,
    pub t30_s: Option<f64>,
    pub rt60_s: Option<f64>,
}

/// One detected low-frequency mode.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RoomMode {
    pub hz: f64,
    pub gain_db: f64,
    pub q: f64,
}

/// One capture's small summary, kept on the analysis so save can resolve the
/// IR later without any audio crossing IPC.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RoomCaptureRef {
    pub handle: String,
    pub point_id: String,
    pub label: String,
    pub channel: String,
    pub sample_rate: u32,
    pub direct_delay_ms: Option<f64>,
    pub snr_db: Option<f64>,
    pub rt60_s: Option<f64>,
    pub level_db: f64,
    pub clipped: bool,
    pub drift_ppm: Option<f64>,
    pub drift_warning: Option<String>,
}

/// Per-channel summary of a measured survey.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RoomChannelSummary {
    /// `left` or `right`.
    pub channel: String,
    /// Averaged 1/6-octave magnitude for this channel.
    pub magnitude: Vec<RoomPoint>,
    /// Narrow dips of this channel, as ranges in Hz. `magnitude` is too smooth
    /// to show them.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub nulls: Option<Vec<(f64, f64)>>,
    /// Mean broadband IR level in dBFS.
    pub level_db: Option<f64>,
    /// Mean direct-arrival delay in milliseconds.
    pub direct_delay_ms: Option<f64>,
    /// Seat SNR in dB.
    pub snr_db: Option<f64>,
    /// Seat RT60 in seconds.
    pub rt60_s: Option<f64>,
    /// Number of positions that contributed to this channel.
    pub points: usize,
    /// 1/6-octave magnitude at each position, so the results graph can
    /// show the spread across spots.
    #[serde(default)]
    pub spots: Vec<RoomSpotCurve>,
}

/// One position's 1/6-octave magnitude for a channel.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RoomSpotCurve {
    /// Survey position id.
    pub point_id: String,
    /// Magnitude averaged over repeat captures at this position.
    pub magnitude: Vec<RoomPoint>,
}

/// Both measured channels plus their match metrics.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RoomChannelAnalysis {
    /// Left-channel summary, when a left (or both) capture exists.
    pub left: Option<RoomChannelSummary>,
    /// Right-channel summary, when a right (or both) capture exists.
    pub right: Option<RoomChannelSummary>,
    /// `left level - right level` in dB (positive means the left is louder).
    pub level_match_db: Option<f64>,
    /// `left delay - right delay` in milliseconds.
    pub delay_match_ms: Option<f64>,
    /// Number of distinct measured positions.
    pub positions: usize,
}

/// Analysis result shared by import, simulation and the UI survey adapter.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RoomAnalysis {
    pub analysis_id: String,
    /// Survey the captures belong to; empty for file/simulated analyses.
    #[serde(default)]
    pub survey_id: String,
    /// Handles + small metrics for every measured capture. Empty for imports.
    #[serde(default)]
    pub captures: Vec<RoomCaptureRef>,
    /// Per-channel curves and match metrics for a measured survey.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub channels: Option<RoomChannelAnalysis>,
    /// Spatial convergence of the running average after the newest capture.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub convergence: Option<nf_room::Convergence>,
    /// `wav`, `rew` or `simulated`.
    pub kind: String,
    /// File name or synthetic preset label.
    pub source: String,
    pub sample_rate: u32,
    pub direct_delay_samples: Option<f64>,
    pub direct_delay_ms: Option<f64>,
    pub direct: Option<RoomDirect>,
    pub snr_db: Option<f64>,
    pub rt60: Option<RoomRt60>,
    pub rt60_bands: Vec<RoomRt60Band>,
    /// 1/6-octave smoothed magnitude, normalized to 0 dB at the mean of 500 Hz to 2 kHz.
    pub magnitude: Vec<RoomPoint>,
    /// Narrow dips of `magnitude`, as in [`RoomChannelSummary`]. `None` when each
    /// channel has its own.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub nulls: Option<Vec<(f64, f64)>>,
    pub modes: Vec<RoomMode>,
    /// False for a REW text export: it carries magnitude but no impulse.
    pub ir_available: bool,
    pub notes: Vec<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RoomCaps {
    pub max_boost_db: f64,
    pub max_cut_db: f64,
    pub max_bands: usize,
    pub min_hz: f64,
    pub max_hz: f64,
    pub null_depth_db: f64,
    pub null_width_octaves: f64,
    pub max_q: f64,
    /// Share of the measured-to-target difference the design corrects, 0.1–1.
    #[serde(default = "default_amount")]
    pub amount: f64,
}

/// Partial caps from the UI. Every field has the same default as
/// [`nf_room::FilterCaps::default`].
#[derive(Clone, Copy, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RoomCapsInput {
    #[serde(default = "default_max_boost")]
    pub max_boost_db: f64,
    #[serde(default = "default_max_cut")]
    pub max_cut_db: f64,
    #[serde(default = "default_max_bands")]
    pub max_bands: usize,
    #[serde(default = "default_min_hz")]
    pub min_hz: f64,
    #[serde(default = "default_max_hz")]
    pub max_hz: f64,
    #[serde(default = "default_null_depth")]
    pub null_depth_db: f64,
    #[serde(default = "default_null_width")]
    pub null_width_octaves: f64,
    #[serde(default = "default_max_q")]
    pub max_q: f64,
    /// Share of the measured-to-target difference to correct, 0.1–1.
    #[serde(default = "default_amount")]
    pub amount: f64,
}

impl Default for RoomCapsInput {
    fn default() -> Self {
        Self {
            max_boost_db: default_max_boost(),
            max_cut_db: default_max_cut(),
            max_bands: default_max_bands(),
            min_hz: default_min_hz(),
            max_hz: default_max_hz(),
            null_depth_db: default_null_depth(),
            null_width_octaves: default_null_width(),
            max_q: default_max_q(),
            amount: default_amount(),
        }
    }
}

fn default_max_boost() -> f64 {
    6.0
}
fn default_max_cut() -> f64 {
    12.0
}
fn default_max_bands() -> usize {
    16
}
fn default_min_hz() -> f64 {
    20.0
}
fn default_max_hz() -> f64 {
    10_000.0
}
fn default_null_depth() -> f64 {
    6.0
}
fn default_null_width() -> f64 {
    1.0 / 6.0
}
fn default_max_q() -> f64 {
    18.0
}
fn default_amount() -> f64 {
    1.0
}

impl RoomCapsInput {
    pub(super) fn resolved(self) -> RoomCaps {
        RoomCaps {
            max_boost_db: self.max_boost_db,
            max_cut_db: self.max_cut_db,
            max_bands: self.max_bands,
            min_hz: self.min_hz,
            max_hz: self.max_hz,
            null_depth_db: self.null_depth_db,
            null_width_octaves: self.null_width_octaves,
            max_q: self.max_q,
            amount: self.amount,
        }
    }

    pub(super) fn to_filter_caps(self) -> FilterCaps {
        FilterCaps {
            max_boost_db: self.max_boost_db,
            max_cut_db: self.max_cut_db,
            max_bands: self.max_bands,
            min_frequency_hz: self.min_hz,
            max_frequency_hz: self.max_hz,
            null_depth_db: self.null_depth_db,
            null_width_octaves: self.null_width_octaves,
            max_q: self.max_q,
        }
    }
}

impl From<RoomCaps> for RoomCapsInput {
    fn from(caps: RoomCaps) -> Self {
        Self {
            max_boost_db: caps.max_boost_db,
            max_cut_db: caps.max_cut_db,
            max_bands: caps.max_bands,
            min_hz: caps.min_hz,
            max_hz: caps.max_hz,
            null_depth_db: caps.null_depth_db,
            null_width_octaves: caps.null_width_octaves,
            max_q: caps.max_q,
            amount: caps.amount,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RoomDesignBand {
    pub hz: f64,
    pub gain_db: f64,
    pub q: f64,
    /// `peaking`, `lowShelf`, `highShelf`, `lowPass`, `highPass`, `notch`,
    /// `bandPass` or `allPass`.
    #[serde(default = "default_band_kind")]
    pub kind: String,
    /// `left`, `right` or `both`.
    #[serde(default = "default_band_channel")]
    pub channel: String,
}

fn default_band_kind() -> String {
    "peaking".to_string()
}

fn default_band_channel() -> String {
    "both".to_string()
}

impl RoomDesignBand {
    pub(super) fn filter_kind(&self) -> FilterKind {
        match self.kind.as_str() {
            "lowShelf" => FilterKind::LowShelf,
            "highShelf" => FilterKind::HighShelf,
            "lowPass" => FilterKind::LowPass,
            "highPass" => FilterKind::HighPass,
            "notch" => FilterKind::Notch,
            "bandPass" => FilterKind::BandPass,
            "allPass" => FilterKind::AllPass,
            _ => FilterKind::Peaking,
        }
    }

    pub(super) fn eq_channel(&self) -> nf_eq::Channel {
        match self.channel.as_str() {
            "left" => nf_eq::Channel::Left,
            "right" => nf_eq::Channel::Right,
            _ => nf_eq::Channel::Both,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RoomDeviation {
    #[serde(rename = "rms20To200Db")]
    pub rms_20_200_db: f64,
    #[serde(rename = "rms200To10kDb")]
    pub rms_200_10k_db: f64,
    #[serde(rename = "rms100To300Db")]
    pub rms_100_300_db: f64,
    pub max_abs_db: f64,
}

/// One designed channel: its bands, curves and deviation metrics.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RoomChannelDesign {
    /// `left` or `right`.
    pub channel: String,
    pub bands: Vec<RoomDesignBand>,
    pub measured: Vec<RoomPoint>,
    pub target: Vec<RoomPoint>,
    pub corrected: Vec<RoomPoint>,
    pub correction: Vec<RoomPoint>,
    pub deviation_before: RoomDeviation,
    pub deviation_after: RoomDeviation,
    /// Static level trim applied to this channel in dB (gain-only match).
    pub gain_trim_db: f64,
    /// Measured broadband level for this channel in dBFS.
    pub level_db: Option<f64>,
    /// Measured direct delay for this channel in milliseconds.
    pub direct_delay_ms: Option<f64>,
}

/// Per-channel design for a stereo measured survey.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RoomChannelDesigns {
    pub left: RoomChannelDesign,
    pub right: RoomChannelDesign,
    pub level_match_db: Option<f64>,
    pub delay_match_ms: Option<f64>,
}

/// The main seat's own curves. A check records one seat, so it is compared
/// with these and not with the average of every spot.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RoomSeatCurves {
    /// Survey position id.
    pub point_id: String,
    pub left: Option<Vec<RoomPoint>>,
    pub right: Option<Vec<RoomPoint>>,
}

/// Designer output, including the curves the UI overlays.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RoomDesignResult {
    pub design_id: String,
    pub analysis_id: String,
    pub sample_rate: u32,
    /// Combined band list; each band names its channel.
    pub bands: Vec<RoomDesignBand>,
    /// Shared preamp for every channel (the most conservative attenuation).
    pub preamp_db: f64,
    pub measured: Vec<RoomPoint>,
    pub target: Vec<RoomPoint>,
    pub corrected: Vec<RoomPoint>,
    pub correction: Vec<RoomPoint>,
    pub deviation_before: RoomDeviation,
    pub deviation_after: RoomDeviation,
    pub caps: RoomCaps,
    pub target_params: TargetParams,
    /// Present when the analysis had per-channel curves.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub channels: Option<RoomChannelDesigns>,
    #[serde(default)]
    pub channel_delay_ms: nf_profile::ChannelDelayMs,
    /// Room target the bands were designed toward. `None` for an imported
    /// correction. For Room Adaptive it carries the fitted slope.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub room_target: Option<RoomTargetSpec>,
    /// Whether the left/right level trim was designed in.
    #[serde(default)]
    pub correct_level: bool,
    /// Largest magnitude difference between the fitted filters and the file,
    /// 20 Hz to 10 kHz, when the design fitted a finished correction.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fit_max_error_db: Option<f64>,
    /// The channel this was designed for, when the user chose one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub channel_selection: Option<String>,
    /// `None` for an imported room and one saved before spots were kept.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub seat: Option<RoomSeatCurves>,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RoomMicInput {
    #[serde(default)]
    pub model: Option<String>,
    #[serde(default)]
    pub serial: Option<String>,
    #[serde(default)]
    pub orientation: Option<String>,
    /// Raw calibration file text. When present it is written as a sidecar and
    /// hashed; the room profile references the original bytes.
    #[serde(default)]
    pub calibration_text: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RoomMicSummary {
    pub model: Option<String>,
    pub serial: Option<String>,
    pub orientation: Option<String>,
    pub sens_factor_db: Option<f64>,
    pub sensitivity_dbfs_at_94_db: Option<f64>,
    pub min_hz: f64,
    pub max_hz: f64,
    pub point_count: usize,
    pub points: Vec<RoomPoint>,
    pub correction: Vec<RoomPoint>,
    /// `response` or `correction`.
    pub polarity: String,
    /// Lowercase hex SHA-256 of the calibration file's text.
    pub sha256: String,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RoomSaveResult {
    pub profile: Profile,
    pub room_profile: RoomProfile,
    /// App-data-relative path of the room document.
    pub room_profile_path: String,
    /// App-data-relative path of the primary IR sidecar.
    pub ir_path: String,
    /// Every IR sidecar written for this profile (one per position/channel).
    pub ir_paths: Vec<String>,
    pub sha256: String,
    pub activated: bool,
}
