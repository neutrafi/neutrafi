use super::ProfileError;
use nf_eq::{Channel, FilterKind, ParametricBand};
use nf_target::{
    TargetParams, TargetPreset, TargetShape, BASS_SHELF_HZ, BASS_SHELF_Q, EAR_GAIN_HZ, EAR_GAIN_Q,
    TREBLE_SHELF_HZ, TREBLE_SHELF_Q,
};
use serde::{Deserialize, Serialize};

/// The one shelf that plays the tilt. The drawn tilt is a shelf faded in above
/// 1 kHz, which no filter can play as such; a steeper shelf further up follows
/// it closely. Fitted over the tilt range at 44.1, 48 and 192 kHz.
const PLAYED_TILT_HZ: f64 = 2_500.0;
const PLAYED_TILT_Q: f64 = 0.7;
const PLAYED_TILT_GAIN: f64 = 1.05;

/// A reference to a target preset plus optional slider/shape overrides.
///
/// Omitting `params`/`shape` uses the preset's documented defaults, which is
/// what the UI stores when the user has not moved a slider.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TargetRef {
    /// Named preset.
    pub preset: TargetPreset,
    /// Slider overrides; `None` means the preset defaults.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub params: Option<TargetParams>,
    /// Shape overrides; `None` means the preset defaults.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub shape: Option<TargetShape>,
}

impl TargetRef {
    /// Reference a preset without overrides.
    pub fn from_preset(preset: TargetPreset) -> Self {
        Self {
            preset,
            params: None,
            shape: None,
        }
    }

    /// Reference a preset with explicit slider values.
    pub fn with_params(preset: TargetPreset, params: TargetParams) -> Self {
        Self {
            preset,
            params: Some(params),
            shape: None,
        }
    }

    /// Slider values, falling back to the preset defaults.
    pub fn resolved_params(&self) -> TargetParams {
        self.params.unwrap_or_else(|| self.preset.params())
    }

    /// Shape values, falling back to the preset defaults.
    pub fn resolved_shape(&self) -> TargetShape {
        self.shape.unwrap_or_else(|| self.preset.shape())
    }

    /// Validate the resolved slider and shape values.
    pub fn validate(&self) -> Result<(), ProfileError> {
        self.resolved_params().validate()?;
        self.resolved_shape().validate()?;
        Ok(())
    }

    /// Resolved response at one frequency.
    pub fn response_db(&self, frequency_hz: f64) -> f64 {
        nf_target::response_db_with_shape(
            &self.resolved_params(),
            &self.resolved_shape(),
            frequency_hz,
        )
    }

    /// The filters that play this target: bass, tilt, treble and ear gain.
    /// Relative to 1 kHz the presets stay within 0.52 dB of
    /// [`response_db`](Self::response_db) from 20 Hz to 20 kHz, and any slider
    /// setting with the ear gain of a preset within 1.1 dB. The worst case is the
    /// treble shelf at 44.1 kHz, which a digital filter narrows near its limit.
    /// A part at 0 dB is a band that changes nothing.
    pub fn filters(&self) -> [ParametricBand; 4] {
        let params = self.resolved_params().clamped();
        let shape = self.resolved_shape().clamped();
        let band = |kind, frequency_hz: f64, gain_db: f64, q: f64| ParametricBand {
            enabled: true,
            kind,
            frequency_hz: frequency_hz as f32,
            gain_db: gain_db as f32,
            q: q as f32,
            channel: Channel::Both,
        };
        [
            band(
                FilterKind::LowShelf,
                BASS_SHELF_HZ,
                params.bass_db,
                BASS_SHELF_Q,
            ),
            band(
                FilterKind::HighShelf,
                PLAYED_TILT_HZ,
                params.tilt_db_at_20k * PLAYED_TILT_GAIN,
                PLAYED_TILT_Q,
            ),
            band(
                FilterKind::HighShelf,
                TREBLE_SHELF_HZ,
                params.treble_db,
                TREBLE_SHELF_Q,
            ),
            band(
                FilterKind::Peaking,
                EAR_GAIN_HZ,
                shape.ear_gain_db,
                EAR_GAIN_Q,
            ),
        ]
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use nf_eq::{EqEngine, GlobalEq};

    fn target(bass_db: f64, tilt_db_at_20k: f64, treble_db: f64, ear_gain_db: f64) -> TargetRef {
        TargetRef {
            shape: Some(TargetShape { ear_gain_db }),
            ..TargetRef::with_params(
                TargetPreset::Preference,
                TargetParams {
                    bass_db,
                    tilt_db_at_20k,
                    treble_db,
                },
            )
        }
    }

    #[test]
    fn the_filters_play_the_curve_the_target_page_draws() {
        let targets = [
            (TargetRef::from_preset(TargetPreset::Flat), 0.52),
            (TargetRef::from_preset(TargetPreset::Preference), 0.52),
            (TargetRef::from_preset(TargetPreset::GentleTilt), 0.52),
            (TargetRef::from_preset(TargetPreset::BassForward), 0.52),
            (target(12.0, 0.0, 6.0, 0.0), 1.1),
            (target(-6.0, -12.0, -6.0, 4.0), 1.1),
            (target(-6.0, 6.0, -6.0, 4.0), 1.1),
            (target(12.0, 6.0, 0.0, 4.0), 1.1),
        ];
        for (target, bound) in targets {
            for rate in [44_100, 48_000, 96_000, 192_000] {
                let engine =
                    EqEngine::with_target(rate, 2, GlobalEq::default(), target.filters().to_vec())
                        .expect("the filters are valid");
                let at_1_khz = engine.response_db(1_000.0);
                for step in 0..=120 {
                    let hz = 20.0 * 1_000.0_f64.powf(f64::from(step) / 120.0);
                    let played = f64::from(engine.response_db(hz as f32) - at_1_khz);
                    let drawn = target.response_db(hz);
                    assert!(
                        (played - drawn).abs() < bound,
                        "{target:?} at {rate} Hz: {hz:.0} Hz plays {played:.2} dB, drawn {drawn:.2} dB"
                    );
                }
            }
        }
    }

    #[test]
    fn a_flat_target_plays_nothing() {
        let flat = TargetRef::from_preset(TargetPreset::Flat);
        let engine =
            EqEngine::with_target(48_000, 2, GlobalEq::default(), flat.filters().to_vec()).unwrap();
        assert!(engine.is_transparent());
    }
}
