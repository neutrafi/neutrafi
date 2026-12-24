//! Data the profile worker publishes to the plugin editor.
//!
//! The editor never compiles filters, reads profile files or walks the audio
//! bank. The background worker computes a complete snapshot (status, profile
//! list and response curves) and the editor only copies it under a short
//! GUI-thread lock. The audio thread never touches this type.

use crate::profile::{ProfileListEntry, ProfileSelection, ProfileStatus};
use crate::target::TargetMode;

/// Number of points in the response graph.
pub const GRAPH_POINTS: usize = 192;
/// Lowest frequency drawn in the response graph.
pub const GRAPH_MIN_HZ: f32 = 20.0;
/// Highest frequency drawn in the response graph.
pub const GRAPH_MAX_HZ: f32 = 20_000.0;

/// Log-spaced frequencies used by the editor graph and its unit tests.
///
/// The values are computed off the audio thread when a snapshot is built.
pub fn graph_frequencies() -> Vec<f32> {
    let log_min = GRAPH_MIN_HZ.log10();
    let log_max = GRAPH_MAX_HZ.log10();
    (0..GRAPH_POINTS)
        .map(|index| {
            let t = index as f32 / (GRAPH_POINTS - 1) as f32;
            10.0_f32.powf(log_min + (log_max - log_min) * t)
        })
        .collect()
}

/// Everything the editor needs for one frame.
#[derive(Clone, Debug)]
pub struct EditorSnapshot {
    /// Monotonic worker revision; useful for diagnostics and repaint hints.
    pub revision: u64,
    /// Host sample rate the current bank was compiled for.
    pub sample_rate: u32,
    /// Latency in samples of the active correction bank: 0 without speaker
    /// delay, the fixed windowed-sinc bulk latency with it.
    pub latency_samples: u32,
    /// Loader status, including the double-correction warning flag.
    pub status: ProfileStatus,
    /// Desktop profiles available in the store, sorted by display name.
    pub profiles: Vec<ProfileListEntry>,
    /// Selected target mode, for the picker's initial value.
    pub target_mode: TargetMode,
    /// Human-readable target label.
    pub target_label: String,
    /// Log-spaced graph frequencies, mirrored from [`graph_frequencies`].
    pub frequencies: Vec<f32>,
    /// Correction-only magnitude response (profile correction and
    /// safety preamp; no target). Every curve is the louder speaker at each
    /// frequency.
    pub correction_db: Vec<f32>,
    /// Selected target magnitude response.
    pub target_db: Vec<f32>,
    /// Applied correction plus target response, i.e. the filter bank the audio
    /// thread is using.
    pub result_db: Vec<f32>,
    /// Largest positive correction boost, for the Auto headroom action.
    pub max_boost_db: f32,
    /// The speakers play different filters, which the curves cannot show.
    pub speakers_differ: bool,
    /// A room, headphone or stored correction plays, not only a target.
    pub corrects: bool,
    /// A room correction plays. It holds its own target, so no other applies.
    pub room: bool,
}

impl Default for EditorSnapshot {
    fn default() -> Self {
        let frequencies = graph_frequencies();
        let zeros = vec![0.0; frequencies.len()];
        Self {
            revision: 0,
            sample_rate: 48_000,
            latency_samples: 0,
            status: ProfileStatus::initial(ProfileSelection::default()),
            profiles: Vec::new(),
            target_mode: TargetMode::Profile,
            target_label: TargetMode::Profile.label().to_string(),
            frequencies,
            correction_db: zeros.clone(),
            target_db: zeros.clone(),
            result_db: zeros,
            max_boost_db: 0.0,
            speakers_differ: false,
            corrects: false,
            room: false,
        }
    }
}

impl EditorSnapshot {
    /// Create a snapshot for a specific host sample rate.
    pub fn for_sample_rate(sample_rate: u32) -> Self {
        Self {
            sample_rate,
            ..Self::default()
        }
    }

    /// Whether the graph has a loaded correction to draw.
    pub fn has_curve_data(&self) -> bool {
        self.status.profile_id.is_some()
            || self.status.state == crate::profile::ProfileRuntimeState::StoredCorrection
    }

    /// Whether the banks that play change the sound at all.
    pub fn changes_the_sound(&self) -> bool {
        self.latency_samples > 0
            || self.speakers_differ
            || self.result_db.iter().any(|gain| gain.abs() >= 0.1)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn graph_frequencies_are_log_spaced_and_cover_the_audio_range() {
        let frequencies = graph_frequencies();
        assert_eq!(frequencies.len(), GRAPH_POINTS);
        assert!((frequencies[0] - GRAPH_MIN_HZ).abs() < 0.01);
        assert!((frequencies[GRAPH_POINTS - 1] - GRAPH_MAX_HZ).abs() < 0.1);
        for pair in frequencies.windows(2) {
            assert!(pair[1] > pair[0], "frequencies must be strictly increasing");
        }
    }

    #[test]
    fn default_snapshot_has_flat_curves() {
        let snapshot = EditorSnapshot::default();
        assert_eq!(snapshot.result_db.len(), GRAPH_POINTS);
        assert!(snapshot.result_db.iter().all(|value| *value == 0.0));
        assert!(!snapshot.has_curve_data());
    }
}
