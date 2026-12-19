//! Room (speaker) target curves.
//!
//! Neutrafi's own parametric shapes, normalised to 0 dB at 1 kHz. No published
//! curve points are copied.
//! Separate from the headphone Preference target in the crate root: room
//! targets never carry the ear-gain bell.
use crate::curve_file::CustomCurve;
use crate::TargetError;
use serde::{Deserialize, Serialize};

/// Footnote shown with every card that names a research source.
pub const TRADEMARK_NOTE: &str =
    "Harman, Brüel & Kjær and Dolby are trademarks of their owners; Neutrafi is not affiliated.";

/// Bass and treble fine-tune range in dB.
pub const FINE_TUNE_RANGE_DB: (f64, f64) = (-6.0, 6.0);

/// Slopes the room-adaptive target may use, in dB per octave (steepest, gentlest).
pub const ADAPTIVE_SLOPE_RANGE: (f64, f64) = (-1.2, -0.3);

/// Room-adaptive slope used before a measurement exists.
pub const DEFAULT_ADAPTIVE_SLOPE: f64 = -0.7;

/// A room target card.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum RoomTargetPreset {
    /// Living-room warm (default).
    LivingRoomWarm,
    /// Natural slope.
    NaturalSlope,
    /// Room-adaptive.
    RoomAdaptive,
    /// Classic hi-fi.
    ClassicHifi,
    /// Studio flat.
    StudioFlat,
    /// Studio reference (Pro).
    StudioReference,
    /// Cinema, large room (Pro).
    CinemaLarge,
    /// Cinema, small room (Pro).
    CinemaSmall,
    /// Movie impact.
    MovieImpact,
    /// Relaxed.
    Relaxed,
    /// Tight bass.
    TightBass,
}

/// An add-on that stacks on any target.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum RoomAddon {
    /// Night: bass and a little treble for low volume. Drawn at full strength.
    Night,
    /// Dialogue: clearer voices.
    Dialogue,
}

/// A quality-assurance tolerance window. An overlay, never a target.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum QaWindow {
    /// ITU-R BS.1116 critical listening rooms.
    ItuBs1116,
    /// EBU Tech 3276 broadcast rooms.
    EbuTech3276,
}

/// Card group in the target library.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum CurveGroup {
    /// Research-backed curves.
    Research,
    /// Standards.
    Standards,
    /// Neutrafi-authored modes.
    NeutrafiMode,
    /// Add-ons.
    AddOn,
    /// QA overlays.
    Overlay,
}

/// Text and flags for one library card.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CurveInfo {
    /// Stable id, the serde name of the preset, add-on or window.
    pub id: &'static str,
    /// Card title.
    pub name: &'static str,
    /// Library group.
    pub group: CurveGroup,
    /// Description, including its source.
    pub description: &'static str,
    /// Kind of evidence behind it.
    pub evidence: &'static str,
    /// Best for.
    pub best_for: &'static str,
    /// Watch out.
    pub watch_out: &'static str,
    /// Shown only with the Pro filter on.
    pub pro: bool,
    /// The default card.
    pub default: bool,
}

/// Bass and treble fine-tune on top of a card.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FineTune {
    /// Bass shelf gain at 105 Hz, dB.
    pub bass_db: f64,
    /// Treble tilt at 20 kHz, dB.
    pub treble_db: f64,
}

impl FineTune {
    /// Check both values are finite and inside [`FINE_TUNE_RANGE_DB`].
    pub fn validate(&self) -> Result<(), TargetError> {
        for (field, value) in [("bassDb", self.bass_db), ("trebleDb", self.treble_db)] {
            if !value.is_finite() {
                return Err(TargetError::NotFinite { field, value });
            }
            if value < FINE_TUNE_RANGE_DB.0 || value > FINE_TUNE_RANGE_DB.1 {
                return Err(TargetError::OutOfRange {
                    field,
                    value,
                    min: FINE_TUNE_RANGE_DB.0,
                    max: FINE_TUNE_RANGE_DB.1,
                });
            }
        }
        Ok(())
    }
}

/// A complete room target: card, adaptive slope, fine-tune and add-ons.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RoomTarget {
    /// The selected card.
    pub preset: RoomTargetPreset,
    /// Slope for [`RoomTargetPreset::RoomAdaptive`], dB/oct. Ignored otherwise.
    pub adaptive_slope_db_per_oct: f64,
    /// Bass and treble fine-tune.
    pub fine_tune: FineTune,
    /// Night strength, 0 (off) to 1 (full).
    pub night_amount: f64,
    /// Dialogue add-on on or off.
    pub dialogue: bool,
    /// Custom curve drawn in the editor or imported from REW/CSV. When set it
    /// replaces the card's curve; `preset` stays as the card it was based on.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub custom: Option<CustomCurve>,
}

impl Default for RoomTarget {
    fn default() -> Self {
        Self {
            preset: RoomTargetPreset::LivingRoomWarm,
            adaptive_slope_db_per_oct: DEFAULT_ADAPTIVE_SLOPE,
            fine_tune: FineTune::default(),
            night_amount: 0.0,
            dialogue: false,
            custom: None,
        }
    }
}

impl RoomTarget {
    /// Check fine-tune, night strength (finite, 0..=1), the adaptive slope
    /// (finite, inside ADAPTIVE_SLOPE_RANGE) and the custom curve, if any.
    pub fn validate(&self) -> Result<(), TargetError> {
        self.fine_tune.validate()?;
        if let Some(custom) = &self.custom {
            custom.validate()?;
        }
        if !self.night_amount.is_finite() {
            return Err(TargetError::NotFinite {
                field: "nightAmount",
                value: self.night_amount,
            });
        }
        if !(0.0..=1.0).contains(&self.night_amount) {
            return Err(TargetError::OutOfRange {
                field: "nightAmount",
                value: self.night_amount,
                min: 0.0,
                max: 1.0,
            });
        }
        if !self.adaptive_slope_db_per_oct.is_finite() {
            return Err(TargetError::NotFinite {
                field: "adaptiveSlopeDbPerOct",
                value: self.adaptive_slope_db_per_oct,
            });
        }
        if !(ADAPTIVE_SLOPE_RANGE.0..=ADAPTIVE_SLOPE_RANGE.1)
            .contains(&self.adaptive_slope_db_per_oct)
        {
            return Err(TargetError::OutOfRange {
                field: "adaptiveSlopeDbPerOct",
                value: self.adaptive_slope_db_per_oct,
                min: ADAPTIVE_SLOPE_RANGE.0,
                max: ADAPTIVE_SLOPE_RANGE.1,
            });
        }
        Ok(())
    }

    /// Target response in dB at `frequency_hz`, 0 dB at 1 kHz.
    pub fn response_db(&self, frequency_hz: f64) -> f64 {
        let base = match &self.custom {
            Some(custom) if frequency_hz.is_finite() && frequency_hz > 0.0 => {
                // Re-normalised here too: an edited curve may have moved 1 kHz.
                custom.response_db(frequency_hz) - custom.response_db(1_000.0)
            }
            Some(_) => 0.0,
            None => preset_db(self.preset, self.adaptive_slope_db_per_oct, frequency_hz),
        };
        let mut db = base + fine_tune_db(self.fine_tune, frequency_hz);
        if self.night_amount > 0.0 {
            db += self.night_amount * addon_db(RoomAddon::Night, frequency_hz);
        }
        if self.dialogue {
            db += addon_db(RoomAddon::Dialogue, frequency_hz);
        }
        db
    }
}

mod catalog;
mod curves;
#[cfg(test)]
mod tests;

pub use catalog::catalog;
#[cfg(test)]
use curves::log2;
pub use curves::{addon_db, fine_tune_db, fit_adaptive_slope, preset_db, qa_window_db};
