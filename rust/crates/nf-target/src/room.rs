//! Room (speaker) target curves.
//!
//! Neutrafi's own parametric shapes, normalised to 0 dB at 1 kHz. No published
//! curve points are copied (the licence policy §A). The values
//! the shapes give are listed in the target notes §3.
//! Separate from the headphone Preference target in the crate root: room
//! targets never carry the ear-gain bell.

use serde::{Deserialize, Serialize};

use crate::curve_file::CustomCurve;
use crate::TargetError;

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

fn log2(x: f64) -> f64 {
    x.log2()
}

/// Low shelf: `gain / (1 + (f / corner)^order)`.
fn low(f: f64, corner: f64, gain: f64, order: f64) -> f64 {
    gain / (1.0 + (f / corner).powf(order))
}

/// High shelf: `gain / (1 + (corner / f)^order)`.
fn high(f: f64, corner: f64, gain: f64, order: f64) -> f64 {
    gain / (1.0 + (corner / f).powf(order))
}

/// Gaussian bell on a log2 axis; `width_oct` is the full width at half maximum.
fn bell(f: f64, centre: f64, gain: f64, width_oct: f64) -> f64 {
    let sigma = width_oct / 2.355;
    gain * (-0.5 * (log2(f / centre) / sigma).powi(2)).exp()
}

/// Constant slope in dB/oct about 1 kHz, held level outside `from..=to`.
fn tilt(f: f64, slope: f64, from: f64, to: f64) -> f64 {
    slope * log2(f.clamp(from, to) / 1_000.0)
}

fn preset_raw_db(preset: RoomTargetPreset, adaptive_slope: f64, f: f64) -> f64 {
    match preset {
        RoomTargetPreset::LivingRoomWarm => low(f, 150.0, 6.6, 4.0) + high(f, 1_800.0, -2.4, 4.0),
        RoomTargetPreset::NaturalSlope => tilt(f, -1.0, 20.0, 20_000.0),
        RoomTargetPreset::RoomAdaptive => tilt(f, adaptive_slope, 20.0, 20_000.0),
        RoomTargetPreset::ClassicHifi => tilt(f, -0.86, 160.0, 20_000.0),
        RoomTargetPreset::StudioFlat => 0.0,
        RoomTargetPreset::StudioReference => {
            let slope = if f <= 1_600.0 {
                0.0
            } else if f <= 10_000.0 {
                -1.5 * log2(f / 1_600.0)
            } else {
                -1.5 * log2(10_000.0 / 1_600.0) - 3.0 * log2(f / 10_000.0)
            };
            low(f, 160.0, 1.0, 4.0) + slope
        }
        RoomTargetPreset::CinemaLarge => {
            if f <= 2_000.0 {
                0.0
            } else {
                -3.0 * log2(f / 2_000.0)
            }
        }
        RoomTargetPreset::CinemaSmall => {
            if f <= 2_000.0 {
                0.0
            } else {
                -1.5 * log2(f / 2_000.0)
            }
        }
        RoomTargetPreset::MovieImpact => low(f, 120.0, 5.5, 4.0) + high(f, 4_000.0, -2.5, 4.0),
        RoomTargetPreset::Relaxed => {
            low(f, 150.0, 2.0, 4.0) + high(f, 3_500.0, -3.0, 3.0) + bell(f, 4_500.0, -1.0, 1.0)
        }
        RoomTargetPreset::TightBass => {
            let bass = if f < 35.0 {
                2.0 - 3.0 * log2(35.0 / f)
            } else if f <= 80.0 {
                2.0
            } else if f <= 250.0 {
                2.0 * (1.0 - log2(f / 80.0) / log2(250.0 / 80.0))
            } else {
                0.0
            };
            let treble = if f > 1_500.0 {
                -5.0 * log2(f / 1_500.0) / log2(20_000.0 / 1_500.0)
            } else {
                0.0
            };
            bass + treble
        }
    }
}

fn addon_raw_db(addon: RoomAddon, f: f64) -> f64 {
    match addon {
        RoomAddon::Night => low(f, 150.0, 5.0, 2.0) + high(f, 8_000.0, 1.5, 2.0),
        RoomAddon::Dialogue => bell(f, 300.0, -1.5, 1.6) + bell(f, 2_500.0, 2.5, 1.4),
    }
}

/// Card response in dB at `frequency_hz`, normalised to 0 dB at 1 kHz.
/// `adaptive_slope` is used only by [`RoomTargetPreset::RoomAdaptive`].
/// Returns 0 for a non-finite or non-positive frequency.
pub fn preset_db(preset: RoomTargetPreset, adaptive_slope: f64, frequency_hz: f64) -> f64 {
    if !frequency_hz.is_finite() || frequency_hz <= 0.0 {
        return 0.0;
    }
    preset_raw_db(preset, adaptive_slope, frequency_hz)
        - preset_raw_db(preset, adaptive_slope, 1_000.0)
}

/// Add-on response at full strength, normalised to 0 dB at 1 kHz.
/// Returns 0 for a non-finite or non-positive frequency.
pub fn addon_db(addon: RoomAddon, frequency_hz: f64) -> f64 {
    if !frequency_hz.is_finite() || frequency_hz <= 0.0 {
        return 0.0;
    }
    addon_raw_db(addon, frequency_hz) - addon_raw_db(addon, 1_000.0)
}

/// Fine-tune response: a 2nd-order low shelf at 105 Hz for bass, and a tilt
/// above 1 kHz reaching `treble_db` at 20 kHz (held level above 20 kHz).
/// 0 dB at 1 kHz. Returns 0 for a non-finite or non-positive frequency.
pub fn fine_tune_db(fine_tune: FineTune, frequency_hz: f64) -> f64 {
    if !frequency_hz.is_finite() || frequency_hz <= 0.0 {
        return 0.0;
    }
    let bass = low(frequency_hz, 105.0, fine_tune.bass_db, 2.0)
        - low(1_000.0, 105.0, fine_tune.bass_db, 2.0);
    let treble = if frequency_hz > 1_000.0 {
        fine_tune.treble_db * log2(frequency_hz.min(20_000.0) / 1_000.0) / log2(20.0)
    } else {
        0.0
    };
    bass + treble
}

/// Lower and upper bound of a QA window in dB, or `None` outside 50 Hz–16 kHz.
pub fn qa_window_db(window: QaWindow, frequency_hz: f64) -> Option<(f64, f64)> {
    if !frequency_hz.is_finite() || !(50.0..=16_000.0).contains(&frequency_hz) {
        return None;
    }
    let f = frequency_hz;
    let lower = match window {
        QaWindow::ItuBs1116 => {
            if f < 250.0 {
                -3.0 - 2.0 * log2(250.0 / f)
            } else if f <= 2_000.0 {
                -3.0
            } else {
                -3.0 - 1.5 * log2(f / 2_000.0)
            }
        }
        QaWindow::EbuTech3276 => {
            if f <= 2_000.0 {
                -3.0
            } else {
                -3.0 - log2(f / 2_000.0)
            }
        }
    };
    Some((lower, 3.0))
}

/// Least-squares slope of measured dB against log2(frequency) over
/// 500 Hz–8 kHz, clamped to [`ADAPTIVE_SLOPE_RANGE`]. Returns
/// [`DEFAULT_ADAPTIVE_SLOPE`] when fewer than 3 finite points fall in the band.
pub fn fit_adaptive_slope(points: &[(f64, f64)]) -> f64 {
    let mut xs: Vec<f64> = Vec::new();
    let mut ys: Vec<f64> = Vec::new();
    for &(hz, db) in points {
        if hz.is_finite() && db.is_finite() && (500.0..=8_000.0).contains(&hz) {
            xs.push(log2(hz));
            ys.push(db);
        }
    }
    if xs.len() < 3 {
        return DEFAULT_ADAPTIVE_SLOPE;
    }
    let n = xs.len() as f64;
    let mean_x = xs.iter().sum::<f64>() / n;
    let mean_y = ys.iter().sum::<f64>() / n;
    let mut sxx = 0.0;
    let mut sxy = 0.0;
    for i in 0..xs.len() {
        let dx = xs[i] - mean_x;
        sxx += dx * dx;
        sxy += dx * (ys[i] - mean_y);
    }
    if sxx == 0.0 {
        return DEFAULT_ADAPTIVE_SLOPE;
    }
    (sxy / sxx).clamp(ADAPTIVE_SLOPE_RANGE.0, ADAPTIVE_SLOPE_RANGE.1)
}

/// Every library card, add-on and overlay, in display order.
pub fn catalog() -> &'static [CurveInfo] {
    &CATALOG
}

static CATALOG: [CurveInfo; 15] = [
    CurveInfo {
        id: "livingRoomWarm",
        name: "Living-room warm",
        group: CurveGroup::Research,
        description: "Based on Harman in-room preference research (Olive, Welti & McMullin, AES 2013).",
        evidence: "Blind listening test",
        best_for: "Most music and films at home. The Neutrafi default.",
        watch_out: "Listeners in the study differed by up to 17 dB in preferred bass. Use the Bass slider freely; small rooms may boom.",
        pro: false,
        default: true,
    },
    CurveInfo {
        id: "naturalSlope",
        name: "Natural slope",
        group: CurveGroup::Research,
        description: "Based on Toole and Olive: a well-behaved speaker in a typical room falls about 1 dB per octave (CTA-2034 predicted in-room response).",
        evidence: "Room physics + listening tests",
        best_for: "Neutral listening with good speakers in an ordinary room.",
        watch_out: "Feels leaner in bass than Living-room warm.",
        pro: false,
        default: false,
    },
    CurveInfo {
        id: "roomAdaptive",
        name: "Room-adaptive",
        group: CurveGroup::Research,
        description: "Follows your own speaker’s measured slope, the principle Toole describes: room reflectivity and speaker directivity set the natural tilt.",
        evidence: "Room physics",
        best_for: "Listeners who trust their speakers; studio and hi-fi alike.",
        watch_out: "Fixes room bass only, so a bright speaker stays bright. The shaded band shows the slopes it allows (−0.3 to −1.2 dB/oct).",
        pro: false,
        default: false,
    },
    CurveInfo {
        id: "classicHifi",
        name: "Classic hi-fi",
        group: CurveGroup::Research,
        description: "Based on the Brüel & Kjær listening-room curve (Møller, 1974).",
        evidence: "Listening tests (1974)",
        best_for: "A gentle, familiar hi-fi balance and a good second opinion.",
        watch_out: "Published versions differ at 20 kHz (−4 to −6 dB). Drawn near the gentler end.",
        pro: false,
        default: false,
    },
    CurveInfo {
        id: "studioFlat",
        name: "Studio flat",
        group: CurveGroup::Standards,
        description: "Flat in-room response, the near-field studio convention. ITU-R BS.1116 and EBU Tech 3276 rooms aim for flat within tolerance.",
        evidence: "Standard practice",
        best_for: "Desk monitors closer than about 1.2 m, and treated rooms.",
        watch_out: "In normal rooms listeners rate flat as thin and bright (Olive et al., AES 2009).",
        pro: false,
        default: false,
    },
    CurveInfo {
        id: "studioReference",
        name: "Studio reference",
        group: CurveGroup::Standards,
        description: "Follows the slope in Dolby’s Atmos Music studio guidance: +1 dB below 160 Hz, −1.5 dB/oct from 1.6 kHz, −3 dB/oct above 10 kHz.",
        evidence: "Industry guidance",
        best_for: "Mixing for streaming and immersive music.",
        watch_out: "The guidance stops at 40 Hz; below that the curve is held level.",
        pro: true,
        default: false,
    },
    CurveInfo {
        id: "cinemaLarge",
        name: "Cinema, large room",
        group: CurveGroup::Standards,
        description: "SMPTE ST 202 / ISO 2969 X-curve: flat to 2 kHz, then −3 dB/oct. Drawn simplified; the standard falls faster above 10 kHz.",
        evidence: "Cinema standard",
        best_for: "Dubbing stages and cinemas only.",
        watch_out: "Sounds dull in a home room. Shown only with Pro curves on.",
        pro: true,
        default: false,
    },
    CurveInfo {
        id: "cinemaSmall",
        name: "Cinema, small room",
        group: CurveGroup::Standards,
        description: "X-curve small-room variant: −1.5 dB/oct above 2 kHz for rooms under 150 m³.",
        evidence: "Cinema practice",
        best_for: "Home theatres checking film mixes made for cinemas.",
        watch_out: "Still darker than any music curve.",
        pro: true,
        default: false,
    },
    CurveInfo {
        id: "movieImpact",
        name: "Movie impact",
        group: CurveGroup::NeutrafiMode,
        description: "Neutrafi-authored: about +5 dB at 80 Hz with softened treble, in the spirit of cinema-processor bass presets.",
        evidence: "Neutrafi-authored",
        best_for: "Action films and games, ideally with a subwoofer.",
        watch_out: "Uses the most headroom, so overall level drops.",
        pro: false,
        default: false,
    },
    CurveInfo {
        id: "relaxed",
        name: "Relaxed",
        group: CurveGroup::NeutrafiMode,
        description: "Neutrafi-authored: gentle bass lift and softer 3–6 kHz for long sessions.",
        evidence: "Neutrafi-authored",
        best_for: "Bright speakers, late sessions and background listening.",
        watch_out: "Less detail. Not for mixing.",
        pro: false,
        default: false,
    },
    CurveInfo {
        id: "tightBass",
        name: "Tight bass",
        group: CurveGroup::NeutrafiMode,
        description: "Neutrafi-authored: +2 dB plateau from 35 to 80 Hz that rolls off below, flat mids, −5 dB at 20 kHz.",
        evidence: "Neutrafi-authored",
        best_for: "Rock and electronic music: punch without boom.",
        watch_out: "Less deep sub-bass than Living-room warm.",
        pro: false,
        default: false,
    },
    CurveInfo {
        id: "night",
        name: "Night",
        group: CurveGroup::AddOn,
        description: "Adds bass and a touch of treble as volume drops, following equal-loudness research (ISO 226 contours). Neutrafi’s own fit; no ISO tables are copied.",
        evidence: "Add-on · dynamic",
        best_for: "Late night and low volume.",
        watch_out: "Drawn at about 20 dB below normal level; it fades out as you turn up.",
        pro: false,
        default: false,
    },
    CurveInfo {
        id: "dialogue",
        name: "Dialogue",
        group: CurveGroup::AddOn,
        description: "Neutrafi-authored: −1.5 dB around 300 Hz and +2.5 dB around 2.5 kHz.",
        evidence: "Add-on",
        best_for: "TV, podcasts and calls.",
        watch_out: "Can turn harsh when loud.",
        pro: false,
        default: false,
    },
    CurveInfo {
        id: "ituBs1116",
        name: "QA window: ITU-R BS.1116",
        group: CurveGroup::Overlay,
        description: "Tolerance window for critical listening rooms, from a secondary summary of BS.1116-3. Verify against the standard.",
        evidence: "Standard · overlay",
        best_for: "Checking a studio room. Not a target.",
        watch_out: "An overlay band. Neutrafi never corrects toward it.",
        pro: true,
        default: false,
    },
    CurveInfo {
        id: "ebuTech3276",
        name: "QA window: EBU Tech 3276",
        group: CurveGroup::Overlay,
        description: "Tolerance window for broadcast reference rooms, from a secondary summary of EBU Tech 3276. Verify against the standard.",
        evidence: "Standard · overlay",
        best_for: "Checking a broadcast or mix room. Not a target.",
        watch_out: "An overlay band. Neutrafi never corrects toward it.",
        pro: true,
        default: false,
    },
];

#[cfg(test)]
mod tests {
    use super::*;

    const FREQS: [f64; 7] = [20.0, 30.0, 100.0, 1_000.0, 3_000.0, 10_000.0, 20_000.0];

    fn assert_close(actual: f64, expected: f64, tol: f64, what: &str) {
        assert!(
            (actual - expected).abs() < tol,
            "{what}: {actual} vs {expected}"
        );
    }

    #[test]
    fn presets_match_reference_values() {
        let rows: [(RoomTargetPreset, [f64; 7]); 11] = [
            (
                RoomTargetPreset::LivingRoomWarm,
                [6.80, 6.79, 5.72, 0.0, -1.92, -2.19, -2.19],
            ),
            (
                RoomTargetPreset::NaturalSlope,
                [5.64, 5.06, 3.32, 0.0, -1.58, -3.32, -4.32],
            ),
            (
                RoomTargetPreset::RoomAdaptive,
                [3.95, 3.54, 2.33, 0.0, -1.11, -2.33, -3.03],
            ),
            (
                RoomTargetPreset::ClassicHifi,
                [2.27, 2.27, 2.27, 0.0, -1.36, -2.86, -3.72],
            ),
            (
                RoomTargetPreset::StudioFlat,
                [0.00, 0.00, 0.00, 0.0, 0.00, 0.00, 0.00],
            ),
            (
                RoomTargetPreset::StudioReference,
                [1.00, 1.00, 0.87, 0.0, -1.36, -3.97, -6.97],
            ),
            (
                RoomTargetPreset::CinemaLarge,
                [0.00, 0.00, 0.00, 0.0, -1.75, -6.97, -9.97],
            ),
            (
                RoomTargetPreset::CinemaSmall,
                [0.00, 0.00, 0.00, 0.0, -0.88, -3.48, -4.98],
            ),
            (
                RoomTargetPreset::MovieImpact,
                [5.50, 5.49, 3.72, 0.0, -0.59, -2.43, -2.49],
            ),
            (
                RoomTargetPreset::Relaxed,
                [2.07, 2.06, 1.74, 0.0, -1.48, -2.83, -2.92],
            ),
            (
                RoomTargetPreset::TightBass,
                [-0.42, 1.33, 1.61, 0.0, -1.34, -3.66, -5.00],
            ),
        ];
        for (preset, expected) in rows {
            for (i, &f) in FREQS.iter().enumerate() {
                let value = preset_db(preset, DEFAULT_ADAPTIVE_SLOPE, f);
                assert_close(value, expected[i], 0.05, &format!("{preset:?} at {f} Hz"));
            }
        }
    }

    #[test]
    fn addons_match_reference_values() {
        let rows: [(RoomAddon, [f64; 7]); 2] = [
            (RoomAddon::Night, [4.78, 4.67, 3.33, 0.0, 0.06, 0.78, 1.16]),
            (
                RoomAddon::Dialogue,
                [-0.15, -0.15, -0.25, 0.0, 2.11, -0.15, -0.15],
            ),
        ];
        for (addon, expected) in rows {
            for (i, &f) in FREQS.iter().enumerate() {
                let value = addon_db(addon, f);
                assert_close(value, expected[i], 0.05, &format!("{addon:?} at {f} Hz"));
            }
        }
    }

    #[test]
    fn everything_is_zero_at_1k_and_finite() {
        let presets = [
            RoomTargetPreset::LivingRoomWarm,
            RoomTargetPreset::NaturalSlope,
            RoomTargetPreset::RoomAdaptive,
            RoomTargetPreset::ClassicHifi,
            RoomTargetPreset::StudioFlat,
            RoomTargetPreset::StudioReference,
            RoomTargetPreset::CinemaLarge,
            RoomTargetPreset::CinemaSmall,
            RoomTargetPreset::MovieImpact,
            RoomTargetPreset::Relaxed,
            RoomTargetPreset::TightBass,
        ];
        let addons = [RoomAddon::Night, RoomAddon::Dialogue];
        let grid: Vec<f64> = (0..200)
            .map(|i| 10.0 * (24_000.0_f64 / 10.0).powf(i as f64 / 199.0))
            .collect();
        for preset in presets {
            let at_1k = preset_db(preset, DEFAULT_ADAPTIVE_SLOPE, 1_000.0);
            assert!(at_1k.abs() < 1e-9, "{preset:?} 1 kHz {at_1k}");
            for &f in &grid {
                let value = preset_db(preset, DEFAULT_ADAPTIVE_SLOPE, f);
                assert!(value.is_finite(), "{preset:?} at {f} Hz: {value}");
            }
            assert_eq!(preset_db(preset, DEFAULT_ADAPTIVE_SLOPE, 0.0), 0.0);
            assert_eq!(preset_db(preset, DEFAULT_ADAPTIVE_SLOPE, -5.0), 0.0);
            assert_eq!(preset_db(preset, DEFAULT_ADAPTIVE_SLOPE, f64::NAN), 0.0);
        }
        for addon in addons {
            let at_1k = addon_db(addon, 1_000.0);
            assert!(at_1k.abs() < 1e-9, "{addon:?} 1 kHz {at_1k}");
            for &f in &grid {
                let value = addon_db(addon, f);
                assert!(value.is_finite(), "{addon:?} at {f} Hz: {value}");
            }
        }
    }

    #[test]
    fn fine_tune_behaves() {
        let treble_up = FineTune {
            bass_db: 0.0,
            treble_db: 3.0,
        };
        let at_20k = fine_tune_db(treble_up, 20_000.0);
        assert_close(at_20k, 3.0, 1e-9, "treble at 20 kHz");
        let at_24k = fine_tune_db(treble_up, 24_000.0);
        assert_close(at_24k, 3.0, 1e-9, "treble at 24 kHz");
        for f in [20.0, 100.0, 1_000.0] {
            let value = fine_tune_db(treble_up, f);
            assert_close(value, 0.0, 1e-9, &format!("treble at {f} Hz"));
        }
        let bass_up = FineTune {
            bass_db: 6.0,
            treble_db: 0.0,
        };
        let at_1k = fine_tune_db(bass_up, 1_000.0);
        assert!(at_1k.abs() < 1e-9, "bass at 1 kHz {at_1k}");
        let at_20 = fine_tune_db(bass_up, 20.0);
        assert!(at_20 > 5.0, "bass at 20 Hz {at_20}");
    }

    #[test]
    fn validation_rejects_bad_values() {
        let too_much_bass = FineTune {
            bass_db: 7.0,
            ..FineTune::default()
        };
        assert!(matches!(
            too_much_bass.validate(),
            Err(TargetError::OutOfRange { .. })
        ));
        let too_much_treble = FineTune {
            treble_db: -6.5,
            ..FineTune::default()
        };
        assert!(matches!(
            too_much_treble.validate(),
            Err(TargetError::OutOfRange { .. })
        ));
        let nan = FineTune {
            bass_db: f64::NAN,
            ..FineTune::default()
        };
        assert!(matches!(nan.validate(), Err(TargetError::NotFinite { .. })));

        RoomTarget::default().validate().unwrap();

        let loud_night = RoomTarget {
            night_amount: 1.5,
            ..RoomTarget::default()
        };
        assert!(loud_night.validate().is_err());
        let steep = RoomTarget {
            adaptive_slope_db_per_oct: -2.0,
            ..RoomTarget::default()
        };
        assert!(steep.validate().is_err());
    }

    #[test]
    fn room_target_sums_its_parts() {
        let target = RoomTarget {
            preset: RoomTargetPreset::MovieImpact,
            fine_tune: FineTune {
                bass_db: 2.0,
                treble_db: -1.0,
            },
            night_amount: 0.5,
            dialogue: true,
            ..RoomTarget::default()
        };
        for f in [50.0, 5_000.0] {
            let expected = preset_db(target.preset, target.adaptive_slope_db_per_oct, f)
                + fine_tune_db(target.fine_tune, f)
                + 0.5 * addon_db(RoomAddon::Night, f)
                + addon_db(RoomAddon::Dialogue, f);
            let actual = target.response_db(f);
            assert_close(actual, expected, 1e-9, &format!("RoomTarget at {f} Hz"));
        }
    }

    fn custom_curve() -> CustomCurve {
        crate::curve_file::parse_curve_text("20 4\n1000 0\n20000 -6\n").expect("curve")
    }

    #[test]
    fn custom_curve_replaces_the_card_and_keeps_the_add_ons() {
        let target = RoomTarget {
            preset: RoomTargetPreset::MovieImpact,
            fine_tune: FineTune {
                bass_db: 1.0,
                treble_db: 0.0,
            },
            dialogue: true,
            custom: Some(custom_curve()),
            ..RoomTarget::default()
        };
        for f in [20.0, 141.0, 1_000.0, 5_000.0, 20_000.0] {
            let expected = custom_curve().response_db(f)
                + fine_tune_db(target.fine_tune, f)
                + addon_db(RoomAddon::Dialogue, f);
            assert_close(target.response_db(f), expected, 1e-9, &format!("{f} Hz"));
        }
        assert_eq!(target.response_db(f64::NAN), 0.0);
    }

    #[test]
    fn custom_curve_is_normalised_at_1_khz_after_editing() {
        let mut curve = custom_curve();
        for point in &mut curve.points {
            point.db += 2.0;
        }
        let target = RoomTarget {
            custom: Some(curve),
            ..RoomTarget::default()
        };
        assert_close(target.response_db(1_000.0), 0.0, 1e-9, "1 kHz");
        assert_close(target.response_db(20.0), 4.0, 1e-9, "20 Hz");
    }

    #[test]
    fn custom_curve_is_validated() {
        let target = RoomTarget {
            custom: Some(custom_curve()),
            ..RoomTarget::default()
        };
        target.validate().unwrap();

        let mut bad = custom_curve();
        bad.points[0].db = 99.0;
        let invalid = RoomTarget {
            custom: Some(bad),
            ..RoomTarget::default()
        };
        assert!(matches!(
            invalid.validate(),
            Err(TargetError::CustomCurve(_))
        ));
    }

    #[test]
    fn adaptive_slope_fit() {
        let freqs: Vec<f64> = (0..25)
            .map(|i| 300.0 * (12_000.0_f64 / 300.0).powf(i as f64 / 24.0))
            .collect();
        let with_slope = |slope: f64| -> Vec<(f64, f64)> {
            freqs
                .iter()
                .map(|&hz| (hz, slope * log2(hz / 1_000.0) + 3.0))
                .collect()
        };
        let fitted = fit_adaptive_slope(&with_slope(-0.8));
        assert_close(fitted, -0.8, 0.01, "fit of -0.8");
        let fitted = fit_adaptive_slope(&with_slope(-2.0));
        assert_close(fitted, -1.2, 0.01, "fit of -2.0 clamped");
        let fitted = fit_adaptive_slope(&with_slope(0.0));
        assert_close(fitted, -0.3, 0.01, "fit of 0.0 clamped");

        assert_eq!(fit_adaptive_slope(&[]), DEFAULT_ADAPTIVE_SLOPE);
        let two_points = [(400.0, 0.0), (600.0, -1.0), (40_000.0, -3.0)];
        assert_eq!(fit_adaptive_slope(&two_points), DEFAULT_ADAPTIVE_SLOPE);

        let mut with_nan = with_slope(-0.8);
        with_nan.push((f64::NAN, 10.0));
        with_nan.push((1_000.0, f64::NAN));
        let fitted = fit_adaptive_slope(&with_nan);
        assert_close(fitted, -0.8, 0.01, "fit ignoring NaN points");
    }

    #[test]
    fn qa_windows() {
        let itu = qa_window_db(QaWindow::ItuBs1116, 1_000.0).unwrap();
        assert_close(itu.0, -3.0, 1e-9, "ITU lower at 1 kHz");
        assert_close(itu.1, 3.0, 1e-9, "ITU upper at 1 kHz");
        let itu_125 = qa_window_db(QaWindow::ItuBs1116, 125.0).unwrap();
        assert_close(itu_125.0, -5.0, 1e-9, "ITU lower at 125 Hz");
        assert!(qa_window_db(QaWindow::ItuBs1116, 40.0).is_none());
        assert!(qa_window_db(QaWindow::ItuBs1116, 17_000.0).is_none());
        let ebu_4k = qa_window_db(QaWindow::EbuTech3276, 4_000.0).unwrap();
        assert_close(ebu_4k.0, -4.0, 1e-9, "EBU lower at 4 kHz");
    }

    #[test]
    fn catalog_is_complete() {
        let entries = catalog();
        assert_eq!(entries.len(), 15);
        for (i, a) in entries.iter().enumerate() {
            for b in &entries[i + 1..] {
                assert!(a.id != b.id, "duplicate catalog id {}", a.id);
            }
        }
        let defaults: Vec<&str> = entries
            .iter()
            .filter(|entry| entry.default)
            .map(|entry| entry.id)
            .collect();
        assert_eq!(defaults, vec!["livingRoomWarm"]);
        let expected = [
            ("livingRoomWarm", RoomTargetPreset::LivingRoomWarm),
            ("naturalSlope", RoomTargetPreset::NaturalSlope),
            ("roomAdaptive", RoomTargetPreset::RoomAdaptive),
            ("classicHifi", RoomTargetPreset::ClassicHifi),
            ("studioFlat", RoomTargetPreset::StudioFlat),
            ("studioReference", RoomTargetPreset::StudioReference),
            ("cinemaLarge", RoomTargetPreset::CinemaLarge),
            ("cinemaSmall", RoomTargetPreset::CinemaSmall),
            ("movieImpact", RoomTargetPreset::MovieImpact),
            ("relaxed", RoomTargetPreset::Relaxed),
            ("tightBass", RoomTargetPreset::TightBass),
        ];
        for (id, preset) in expected {
            assert!(
                preset_db(preset, DEFAULT_ADAPTIVE_SLOPE, 1_000.0).abs() < 1e-9,
                "sanity: {preset:?} exists"
            );
            let found = entries.iter().any(|entry| entry.id == id);
            assert!(found, "catalog entry for {id} ({preset:?}) missing");
        }
        assert!(entries.iter().any(|entry| entry.id == "night"));
        assert!(entries.iter().any(|entry| entry.id == "dialogue"));
        assert!(entries.iter().any(|entry| entry.id == "ituBs1116"));
        assert!(entries.iter().any(|entry| entry.id == "ebuTech3276"));
    }
}
