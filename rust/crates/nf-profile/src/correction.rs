use super::{
    validate_gain, validate_points, validate_sha256, CorrectionGainCap, ProfileError, RoomRef,
    MAX_CORRECTION_BANDS, MAX_CORRECTION_PREAMP_DB, MIN_CORRECTION_PREAMP_DB,
};
use nf_eq::{GlobalEq, ParametricBand};
use serde::{Deserialize, Serialize};

/// A point in an imported response table, in Hz and dB.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ResponsePoint {
    /// Frequency in Hz.
    pub hz: f32,
    /// Gain/response in dB.
    pub db: f32,
}

/// How far the first or last point of a curve may lie from a band and still
/// count for it, as a share of the band's frequency. Files label the lowest
/// band 31.25, 31.5 or 32 Hz, and ours is at 31 Hz.
pub const BAND_EDGE_TOLERANCE: f32 = 0.04;

/// How an imported headphone correction is represented.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum HeadphoneCorrectionKind {
    /// Neutrafi parametric bands (`Preamp:` + `Filter:` lines).
    Parametric,
    /// An imported `GraphicEQ:` response, kept as a table.
    Graphic,
    /// A two-column frequency/response table.
    Response,
}

impl HeadphoneCorrectionKind {
    fn label(self) -> &'static str {
        match self {
            Self::Parametric => "parametric",
            Self::Graphic => "graphic",
            Self::Response => "response",
        }
    }
}

/// User-imported headphone correction.
///
/// `source` is the user's file name (never a bundled third-party result);
/// `file_sha256` is the hash of the exact bytes that were imported, so a later
/// re-import can prove it is the same file.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HeadphoneCorrection {
    /// User-supplied model name, for example "My HD 600".
    pub model_name: String,
    /// Where the user got the file (normally its file name).
    pub source: String,
    /// SHA-256 of the original imported file, 64 lowercase hex characters.
    pub file_sha256: String,
    /// Representation of the imported correction.
    pub kind: HeadphoneCorrectionKind,
    /// Parametric bands. Empty for graphic/response corrections.
    #[serde(default)]
    pub bands: Vec<ParametricBand>,
    /// Response-table points. Empty for parametric corrections.
    #[serde(default)]
    pub points: Vec<ResponsePoint>,
    /// Preamp attenuation applied before the bands/table, in dB.
    #[serde(default)]
    pub preamp_db: f32,
}

impl HeadphoneCorrection {
    /// Validate the correction independently of its containing profile.
    pub fn validate(&self) -> Result<(), ProfileError> {
        if self.model_name.trim().is_empty() {
            return Err(ProfileError::EmptyModelName);
        }
        if self.source.trim().is_empty() {
            return Err(ProfileError::EmptySource);
        }
        validate_sha256("fileSha256", &self.file_sha256)?;
        if !self.preamp_db.is_finite()
            || self.preamp_db < MIN_CORRECTION_PREAMP_DB
            || self.preamp_db > MAX_CORRECTION_PREAMP_DB
        {
            return Err(ProfileError::CorrectionPreampOutOfRange(self.preamp_db));
        }

        match self.kind {
            HeadphoneCorrectionKind::Parametric => {
                if self.bands.is_empty() || !self.points.is_empty() {
                    return Err(ProfileError::InconsistentCorrection {
                        kind: self.kind.label(),
                        expected: "one or more bands and no points",
                    });
                }
                if self.bands.len() > MAX_CORRECTION_BANDS {
                    return Err(ProfileError::TooManyCorrectionBands(self.bands.len()));
                }
                for (index, band) in self.bands.iter().enumerate() {
                    band.validate(index)
                        .map_err(|source| ProfileError::InvalidCorrectionBand { index, source })?;
                    if band.kind.uses_gain() {
                        validate_gain(index, band.gain_db, CorrectionGainCap::Headphone)?;
                    }
                }
            }
            HeadphoneCorrectionKind::Graphic | HeadphoneCorrectionKind::Response => {
                if self.points.is_empty() || !self.bands.is_empty() {
                    return Err(ProfileError::InconsistentCorrection {
                        kind: self.kind.label(),
                        expected: "one or more points and no bands",
                    });
                }
                validate_points(&self.points)?;
            }
        }
        Ok(())
    }

    /// Largest positive gain in the correction. Useful for setting safety
    /// headroom (the static attenuation should cancel this boost).
    pub fn suggested_headroom_db(&self) -> f32 {
        let mut max = 0.0_f32;
        for band in &self.bands {
            if band.enabled && band.kind.uses_gain() {
                max = max.max(band.gain_db);
            }
        }
        for point in &self.points {
            max = max.max(point.db);
        }
        max.clamp(0.0, 24.0)
    }

    /// Build the runtime EQ document for a parametric correction. Returns
    /// `None` for table-based imports, which the correction stage must fit or
    /// convolve instead.
    pub fn to_global_eq(&self) -> Option<GlobalEq> {
        if self.kind != HeadphoneCorrectionKind::Parametric {
            return None;
        }
        let eq = GlobalEq {
            preamp_db: self.preamp_db,
            parametric: nf_eq::ParametricEq {
                bands: self.bands.clone(),
                ..Default::default()
            },
            ..Default::default()
        };
        Some(eq)
    }

    /// The level of the curve for a band at `band_hz`. An end of the curve
    /// within [`BAND_EDGE_TOLERANCE`] of the band counts for it; a band further
    /// outside gets `None`. Everything that turns a curve into bands uses this.
    pub fn band_response_db(&self, band_hz: f32) -> Option<f32> {
        self.point_response_db(band_hz).or_else(|| {
            let [first, .., last] = self.points.as_slice() else {
                return None;
            };
            [first, last]
                .into_iter()
                .find(|end| (end.hz - band_hz).abs() <= band_hz * BAND_EDGE_TOLERANCE)
                .map(|end| end.db)
        })
    }

    /// Log-frequency interpolation inside the imported range. Returns `None`
    /// outside it: Neutrafi never extrapolates an imported correction.
    pub fn point_response_db(&self, frequency_hz: f32) -> Option<f32> {
        if self.kind == HeadphoneCorrectionKind::Parametric
            || self.points.len() < 2
            || !frequency_hz.is_finite()
        {
            return None;
        }
        let first = self.points.first()?;
        let last = self.points.last()?;
        if frequency_hz < first.hz || frequency_hz > last.hz {
            return None;
        }
        for point in &self.points {
            if (point.hz - frequency_hz).abs() < 1e-4 {
                return Some(point.db);
            }
        }
        for pair in self.points.windows(2) {
            let (low, high) = (pair[0], pair[1]);
            if frequency_hz >= low.hz && frequency_hz <= high.hz {
                let span = (high.hz / low.hz).ln();
                if span.abs() < f32::EPSILON {
                    return Some(high.db);
                }
                let t = (frequency_hz / low.hz).ln() / span;
                return Some(low.db + (high.db - low.db) * t);
            }
        }
        None
    }
}

/// What the Correction stage applies. Room and headphone correction are
/// mutually exclusive, matching the one-correction-per-profile rule.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(tag = "mode", rename_all = "camelCase")]
pub enum Correction {
    /// No correction.
    #[default]
    None,
    /// Imported headphone correction.
    Headphone(HeadphoneCorrection),
    /// Reference to a room-correction document.
    Room(RoomRef),
}

impl Correction {
    /// Validate the active correction.
    pub fn validate(&self) -> Result<(), ProfileError> {
        match self {
            Self::None => Ok(()),
            Self::Headphone(correction) => correction.validate(),
            Self::Room(room) => room.validate(),
        }
    }

    /// Executable biquad bands for the dedicated Correction stage.
    pub fn bands(&self) -> &[ParametricBand] {
        match self {
            Self::None => &[],
            Self::Headphone(correction) => &correction.bands,
            Self::Room(room) => &room.bands,
        }
    }

    /// Designed attenuation in dB (≤ 0).
    pub fn preamp_db(&self) -> f32 {
        match self {
            Self::None => 0.0,
            Self::Headphone(correction) => correction.preamp_db,
            Self::Room(room) => room.preamp_db,
        }
    }

    /// Whether this profile actually carries a correction.
    pub fn is_none(&self) -> bool {
        matches!(self, Self::None)
    }
}
