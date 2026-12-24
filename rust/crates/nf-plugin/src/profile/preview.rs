//! Curve previews for the editor.
#![allow(clippy::wildcard_imports)]

use super::*;

/// A load request handed to the background worker.
#[derive(Debug, Clone, PartialEq)]
pub struct WorkerRequest {
    /// Host sample rate the bank is compiled for.
    pub sample_rate: u32,
    /// Which correction source to use.
    pub selection: ProfileSelection,
    /// The portable correction document stored in plugin state, used by
    /// [`ProfileMode::StoredCorrection`].
    pub fallback_correction_json: String,
    /// Explicit profile store directory. `None` resolves the platform default
    /// (or `NEUTRAFI_PROFILE_DIR`); tests and embedders can pass one.
    pub profiles_dir: Option<PathBuf>,
    /// Target curve and Preference amounts selected in the editor.
    pub target: TargetSettings,
}

impl WorkerRequest {
    /// The request for what the plugin parameters say now.
    pub fn from_params(
        params: &PluginParams,
        sample_rate: u32,
        profiles_dir: Option<PathBuf>,
    ) -> Self {
        Self {
            sample_rate,
            selection: params.profile_selection(),
            fallback_correction_json: params.correction_json_string(),
            profiles_dir,
            target: params.target_settings(),
        }
    }

    /// The profile store to read: the explicit one, or the desktop app's.
    pub(super) fn store_dir(&self) -> Option<PathBuf> {
        self.profiles_dir.clone().or_else(desktop_profiles_dir)
    }

    /// The same host rate and store with the parameters read again.
    pub(super) fn with_params(&self, params: &PluginParams) -> Self {
        Self::from_params(params, self.sample_rate, self.profiles_dir.clone())
    }
}

/// Response curves computed by the worker for the editor graph.
#[derive(Clone, Debug)]
pub(super) struct CurvePreview {
    pub(super) correction_db: Vec<f32>,
    pub(super) target_db: Vec<f32>,
    pub(super) result_db: Vec<f32>,
    pub(super) max_boost_db: f32,
    /// The speakers play different filters. The lines show the louder one, so
    /// they can be flat while the other one is turned down.
    pub(super) speakers_differ: bool,
}

impl CurvePreview {
    pub(super) fn compute(
        correction_bank: &CorrectionCoreBank,
        eq_bank: &EqBank,
        eq_without_target: &EqBank,
        target: Option<&TargetRef>,
        headroom_db: f32,
    ) -> Self {
        let frequencies = graph_frequencies();
        // One line stands for both speakers: the louder one at each frequency,
        // which is also the one the headroom is measured on.
        let speakers_db = |eq: &EqBank, frequency_hz: f32| {
            [0, 1].map(|channel| played_response_db(correction_bank, eq, channel, frequency_hz))
        };
        let louder_speaker_db = |eq: &EqBank, frequency_hz: f32| {
            let [left, right] = speakers_db(eq, frequency_hz);
            left.max(right)
        };
        // Correction view: the profile correction without the target. Result
        // view: the complete chain, with the automatic headroom it plays.
        let correction_db: Vec<f32> = frequencies
            .iter()
            .map(|frequency| louder_speaker_db(eq_without_target, *frequency).clamp(-120.0, 48.0))
            .collect();
        let target_db: Vec<f32> = frequencies
            .iter()
            .map(|frequency| {
                target
                    .map(|target| target.response_db(f64::from(*frequency)) as f32)
                    .unwrap_or(0.0)
                    .clamp(-120.0, 48.0)
            })
            .collect();
        let result_db: Vec<f32> = frequencies
            .iter()
            .map(|frequency| {
                (louder_speaker_db(eq_bank, *frequency) + headroom_db).clamp(-120.0, 48.0)
            })
            .collect();
        // What Auto still has to cut: the result already carries the automatic
        // headroom.
        let max_boost_db = result_db.iter().copied().fold(0.0_f32, f32::max);
        let speakers_differ = frequencies.iter().any(|frequency| {
            let [left, right] = speakers_db(eq_bank, *frequency);
            (left - right).abs() >= 0.1
        });
        Self {
            correction_db,
            target_db,
            result_db,
            max_boost_db,
            speakers_differ,
        }
    }

    pub(super) fn flat() -> Self {
        let zeros = vec![0.0; graph_frequencies().len()];
        Self {
            correction_db: zeros.clone(),
            target_db: zeros.clone(),
            result_db: zeros,
            max_boost_db: 0.0,
            speakers_differ: false,
        }
    }
}
