//! Correction settings: the document the control thread edits.
//!
//! The settings type is independent of `nf-eq`'s user EQ document even though
//! it reuses the same [`nf_eq::ParametricBand`] vocabulary. That is deliberate:
//! the room correction caps (+6 dB boost / −12 dB cut) are stricter than the
//! user EQ caps (±24 dB), and correction is a separate stage in the signal
//! path. Imported headphone correction uses its own wider caps (±20 dB).

use crate::{MAX_SAMPLE_RATE, MIN_SAMPLE_RATE};
use nf_eq::{
    graphic_gains_for_curve, Channel, FilterKind, ParametricBand, GRAPHIC_BAND_COUNT,
    GRAPHIC_FREQUENCIES_HZ, GRAPHIC_Q,
};
use nf_profile::{Correction, HeadphoneCorrectionKind, Profile};
use serde::{Deserialize, Serialize};

/// Maximum correction bands in the live stage.
pub const MAX_CORRECTION_BANDS: usize = 16;
pub use nf_profile::{
    CorrectionGainCap, MAX_HEADPHONE_CORRECTION_BOOST_DB, MAX_ROOM_CORRECTION_BOOST_DB,
    MIN_HEADPHONE_CORRECTION_GAIN_DB, MIN_ROOM_CORRECTION_GAIN_DB,
};
/// Most negative correction preamp.
pub const MIN_CORRECTION_PREAMP_DB: f32 = -24.0;
/// Correction preamp never adds positive make-up gain.
pub const MAX_CORRECTION_PREAMP_DB: f32 = 0.0;

/// Where the correction came from. This is descriptive, never a reason to
/// change the DSP; room and headphone correction share the same stage.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum CorrectionSource {
    /// No correction.
    #[default]
    None,
    /// Speaker/room correction designed by `nf-room`.
    Room,
    /// User-imported headphone correction.
    Headphone,
}

/// Errors from validating or compiling correction settings.
#[derive(Debug, thiserror::Error, Clone, PartialEq)]
pub enum CorrectionError {
    #[error("sample rate must be between {MIN_SAMPLE_RATE} and {MAX_SAMPLE_RATE} Hz (got {0})")]
    InvalidSampleRate(u32),
    #[error("correction has {0} bands; maximum is {MAX_CORRECTION_BANDS}")]
    TooManyBands(usize),
    #[error("correction band {index} has an invalid frequency {value} Hz")]
    InvalidFrequency { index: usize, value: f32 },
    #[error("correction band {index} has an invalid Q {value}")]
    InvalidQ { index: usize, value: f32 },
    #[error("correction band {index} gain {value} dB is outside the {cap}")]
    InvalidGain {
        index: usize,
        value: f32,
        cap: CorrectionGainCap,
    },
    #[error(
        "correction preamp {0} dB is outside \
         {MIN_CORRECTION_PREAMP_DB}..{MAX_CORRECTION_PREAMP_DB} dB"
    )]
    InvalidPreamp(f32),
    #[error("interleaved buffer length {len} is not a multiple of {channels} channels")]
    InvalidBufferLength { len: usize, channels: usize },
    #[error("correction profile: {0}")]
    Profile(String),
}

/// Editable Correction-stage document.
///
/// `preamp_db` is the correction design's attenuation (normally the negative of
/// the largest designed boost). The stage additionally computes its own
/// headroom from the summed cascade response and uses whichever attenuation is
/// larger, so a hand-edited or overly optimistic preamp can never cause
/// clipping.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CorrectionSettings {
    /// Whether the filter cascade is active. `false` leaves the stage at its
    /// preamp only; the desktop chain then plays the untouched input instead.
    pub enabled: bool,
    /// Source label for the UI/profile.
    pub source: CorrectionSource,
    /// Per-channel biquad bands.
    #[serde(default)]
    pub bands: Vec<ParametricBand>,
    /// Designed attenuation in dB (≤ 0).
    #[serde(default)]
    pub preamp_db: f32,
}

impl Default for CorrectionSettings {
    fn default() -> Self {
        Self {
            enabled: true,
            source: CorrectionSource::None,
            bands: Vec::new(),
            preamp_db: 0.0,
        }
    }
}

impl CorrectionSettings {
    /// Settings that represent no correction at all.
    pub fn none() -> Self {
        Self {
            enabled: false,
            ..Self::default()
        }
    }

    /// The gain caps for this document's bands. Imported headphone correction
    /// gets its own caps; room correction and unlabelled settings keep the
    /// stricter room caps.
    pub fn gain_cap(&self) -> CorrectionGainCap {
        if self.source == CorrectionSource::Headphone {
            CorrectionGainCap::Headphone
        } else {
            CorrectionGainCap::Room
        }
    }

    /// Validate against the correction caps.
    pub fn validate(&self) -> Result<(), CorrectionError> {
        let cap = self.gain_cap();
        if self.bands.len() > MAX_CORRECTION_BANDS {
            return Err(CorrectionError::TooManyBands(self.bands.len()));
        }
        if !self.preamp_db.is_finite()
            || self.preamp_db < MIN_CORRECTION_PREAMP_DB
            || self.preamp_db > MAX_CORRECTION_PREAMP_DB
        {
            return Err(CorrectionError::InvalidPreamp(self.preamp_db));
        }
        for (index, band) in self.bands.iter().enumerate() {
            if !band.frequency_hz.is_finite() || !(1.0..=24_000.0).contains(&band.frequency_hz) {
                return Err(CorrectionError::InvalidFrequency {
                    index,
                    value: band.frequency_hz,
                });
            }
            if !band.q.is_finite() || !(0.1..=18.0).contains(&band.q) {
                return Err(CorrectionError::InvalidQ {
                    index,
                    value: band.q,
                });
            }
            if band.kind.uses_gain() && !cap.contains(band.gain_db) {
                return Err(CorrectionError::InvalidGain {
                    index,
                    value: band.gain_db,
                    cap,
                });
            }
        }
        Ok(())
    }

    /// Largest positive band gain, ignoring non-gain filter types.
    pub fn max_band_boost_db(&self) -> f32 {
        self.bands
            .iter()
            .filter(|band| band.enabled && band.kind.uses_gain())
            .map(|band| band.gain_db)
            .fold(0.0_f32, f32::max)
    }

    /// Build correction settings from a validated profile.
    ///
    /// * `Correction::Room` reads the executable bands carried by the room
    ///   reference (the authoritative room document remains the source of the
    ///   design, but the profile no longer mirrors it into `eq.userEq`).
    /// * `Correction::Headphone` uses the parametric bands directly. Graphic
    ///   and response imports are sampled at the ten ISO graphic centres, the
    ///   same approximation the plugin uses, so they never fall back to the
    ///   user EQ.
    pub fn from_profile(profile: &Profile) -> Result<Self, CorrectionError> {
        match &profile.correction {
            Correction::None => Ok(Self::none()),
            Correction::Room(room) => {
                let settings = Self {
                    enabled: true,
                    source: CorrectionSource::Room,
                    bands: room.bands.clone(),
                    preamp_db: room.preamp_db,
                };
                settings
                    .validate()
                    .map_err(|error| CorrectionError::Profile(error.to_string()))?;
                Ok(settings)
            }
            Correction::Headphone(headphone) => {
                let bands = match headphone.kind {
                    HeadphoneCorrectionKind::Parametric => headphone.bands.clone(),
                    HeadphoneCorrectionKind::Graphic | HeadphoneCorrectionKind::Response => {
                        sample_graphic_bands(headphone)
                    }
                };
                let settings = Self {
                    enabled: true,
                    source: CorrectionSource::Headphone,
                    bands,
                    preamp_db: headphone.preamp_db,
                };
                settings
                    .validate()
                    .map_err(|error| CorrectionError::Profile(error.to_string()))?;
                Ok(settings)
            }
        }
    }

    /// Like [`from_profile`](Self::from_profile), but the ten ISO-centre graphic
    /// bands of a sampled graphic/response headphone correction are returned as
    /// gains instead of cascade bands. The plugin sums those gains with its
    /// target and user graphic bands into one biquad per centre, so they must
    /// not also run as a separate cascade stage. Desktop paths keep using
    /// [`from_profile`](Self::from_profile).
    pub fn from_profile_split(
        profile: &Profile,
    ) -> Result<(Self, [f32; GRAPHIC_BAND_COUNT]), CorrectionError> {
        let mut settings = Self::from_profile(profile)?;
        let mut graphic_db = [0.0_f32; GRAPHIC_BAND_COUNT];
        if let Correction::Headphone(headphone) = &profile.correction {
            if matches!(
                headphone.kind,
                HeadphoneCorrectionKind::Graphic | HeadphoneCorrectionKind::Response
            ) {
                // `sample_graphic_bands` yields exactly one band per centre, in
                // centre order.
                for (slot, band) in graphic_db.iter_mut().zip(settings.bands.iter()) {
                    *slot = band.gain_db;
                }
                settings.bands.clear();
            }
        }
        Ok((settings, graphic_db))
    }

    /// Convert to the `nf-profile` representation for a room correction. This
    /// is used when a room design is saved, so the profile carries the same
    /// bands the live stage applies instead of copying them into `userEq`.
    pub fn to_room_bands(&self) -> Vec<ParametricBand> {
        self.bands.clone()
    }
}

/// Ten bands that together play the imported curve at their centres.
fn sample_graphic_bands(headphone: &nf_profile::HeadphoneCorrection) -> Vec<ParametricBand> {
    let curve = GRAPHIC_FREQUENCIES_HZ.map(|hz| headphone.point_response_db(hz).unwrap_or(0.0));
    GRAPHIC_FREQUENCIES_HZ
        .into_iter()
        .zip(graphic_gains_for_curve(
            curve,
            nf_profile::MAX_HEADPHONE_CORRECTION_BOOST_DB,
        ))
        .map(|(frequency_hz, gain_db)| ParametricBand {
            enabled: true,
            kind: FilterKind::Peaking,
            frequency_hz,
            gain_db,
            q: GRAPHIC_Q,
            channel: Channel::Both,
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use nf_eq::FilterKind;
    use nf_profile::{Correction, HeadphoneCorrection, RoomRef};

    fn band(frequency_hz: f32, gain_db: f32) -> ParametricBand {
        ParametricBand {
            enabled: true,
            kind: FilterKind::Peaking,
            frequency_hz,
            gain_db,
            q: 1.0,
            channel: Channel::Both,
        }
    }

    #[test]
    fn default_is_a_level_matched_no_op() {
        let settings = CorrectionSettings::default();
        settings.validate().expect("valid");
        assert_eq!(settings.max_band_boost_db(), 0.0);
    }

    #[test]
    fn caps_are_enforced() {
        let mut settings = CorrectionSettings {
            bands: vec![band(1_000.0, 6.5)],
            ..CorrectionSettings::default()
        };
        assert!(matches!(
            settings.validate(),
            Err(CorrectionError::InvalidGain { .. })
        ));
        settings.bands[0].gain_db = -12.5;
        assert!(settings.validate().is_err());
        settings.bands[0].gain_db = 0.0;
        settings.preamp_db = 1.0;
        assert!(matches!(
            settings.validate(),
            Err(CorrectionError::InvalidPreamp(1.0))
        ));
        settings.preamp_db = -25.0;
        assert!(settings.validate().is_err());
    }

    #[test]
    fn headphone_source_takes_the_wider_caps_and_room_keeps_the_narrow_ones() {
        let headphone = CorrectionSettings {
            source: CorrectionSource::Headphone,
            bands: vec![band(1_000.0, 20.0), band(2_000.0, -20.0)],
            ..CorrectionSettings::default()
        };
        assert_eq!(headphone.gain_cap(), CorrectionGainCap::Headphone);
        headphone.validate().expect("±20 dB headphone bands");

        let mut too_loud = headphone.clone();
        too_loud.bands[0].gain_db = 20.5;
        assert!(matches!(
            too_loud.validate(),
            Err(CorrectionError::InvalidGain {
                index: 0,
                cap: CorrectionGainCap::Headphone,
                ..
            })
        ));

        let room = CorrectionSettings {
            source: CorrectionSource::Room,
            bands: vec![band(1_000.0, 7.0)],
            ..CorrectionSettings::default()
        };
        assert_eq!(room.gain_cap(), CorrectionGainCap::Room);
        assert!(matches!(
            room.validate(),
            Err(CorrectionError::InvalidGain {
                cap: CorrectionGainCap::Room,
                ..
            })
        ));
        // Unlabelled settings keep the room caps, the stricter pair.
        let unlabelled = CorrectionSettings {
            bands: vec![band(1_000.0, 7.0)],
            ..CorrectionSettings::default()
        };
        assert_eq!(unlabelled.gain_cap(), CorrectionGainCap::Room);
        assert!(unlabelled.validate().is_err());
    }

    #[test]
    fn room_profile_picks_up_the_dedicated_bands() {
        let mut profile = nf_profile::Profile::from_json(include_str!(
            "../../../fixtures/profiles/example-profile.json"
        ))
        .expect("fixture");
        profile.correction = Correction::Room(RoomRef {
            channel_delay_ms: Default::default(),
            profile_id: "rm_1".to_string(),
            path: "room/rm_1/profile.json".to_string(),
            sha256: "a".repeat(64),
            bands: vec![band(80.0, -4.0), band(300.0, 3.0)],
            preamp_db: -3.0,
            target: None,
            saved_targets: Vec::new(),
        });
        let settings = CorrectionSettings::from_profile(&profile).expect("settings");
        assert_eq!(settings.source, CorrectionSource::Room);
        assert_eq!(settings.bands.len(), 2);
        assert_eq!(settings.preamp_db, -3.0);
    }

    #[test]
    fn split_moves_graphic_headphone_bands_out_of_the_cascade() {
        let mut profile = nf_profile::Profile::from_json(include_str!(
            "../../../fixtures/profiles/example-profile.json"
        ))
        .expect("fixture");
        profile.correction = Correction::Headphone(HeadphoneCorrection {
            model_name: "Test".to_string(),
            source: "graphic.txt".to_string(),
            file_sha256: "a".repeat(64),
            kind: HeadphoneCorrectionKind::Graphic,
            bands: Vec::new(),
            points: vec![
                nf_profile::ResponsePoint { hz: 20.0, db: 4.0 },
                nf_profile::ResponsePoint {
                    hz: 20_000.0,
                    db: -3.0,
                },
            ],
            preamp_db: -4.0,
        });
        let unsplit = CorrectionSettings::from_profile(&profile).expect("unsplit");
        let (split, graphic) = CorrectionSettings::from_profile_split(&profile).expect("split");
        assert!(split.bands.is_empty());
        assert_eq!(split.preamp_db, unsplit.preamp_db);
        assert_eq!(split.source, unsplit.source);
        for (index, gain) in graphic.iter().enumerate() {
            assert_eq!(*gain, unsplit.bands[index].gain_db);
        }
    }

    #[test]
    fn split_keeps_parametric_and_room_bands_in_the_cascade() {
        let mut profile = nf_profile::Profile::from_json(include_str!(
            "../../../fixtures/profiles/example-profile.json"
        ))
        .expect("fixture");
        profile.correction = Correction::Room(RoomRef {
            channel_delay_ms: Default::default(),
            profile_id: "rm_1".to_string(),
            path: "room/rm_1/profile.json".to_string(),
            sha256: "a".repeat(64),
            bands: vec![band(1_000.0, -2.0)],
            preamp_db: -1.0,
            target: None,
            saved_targets: Vec::new(),
        });
        let (split, graphic) = CorrectionSettings::from_profile_split(&profile).expect("split");
        assert_eq!(split.bands.len(), 1);
        assert!(graphic.iter().all(|gain| *gain == 0.0));
    }

    #[test]
    fn graphic_headphone_correction_is_routed_into_the_stage() {
        let mut profile = nf_profile::Profile::from_json(include_str!(
            "../../../fixtures/profiles/example-profile.json"
        ))
        .expect("fixture");
        profile.correction = Correction::Headphone(HeadphoneCorrection {
            model_name: "Test".to_string(),
            source: "graphic.txt".to_string(),
            file_sha256: "a".repeat(64),
            kind: HeadphoneCorrectionKind::Graphic,
            bands: Vec::new(),
            points: vec![
                nf_profile::ResponsePoint { hz: 20.0, db: 4.0 },
                nf_profile::ResponsePoint {
                    hz: 20_000.0,
                    db: -3.0,
                },
            ],
            preamp_db: -4.0,
        });
        let settings = CorrectionSettings::from_profile(&profile).expect("settings");
        assert_eq!(settings.source, CorrectionSource::Headphone);
        assert_eq!(settings.bands.len(), GRAPHIC_FREQUENCIES_HZ.len());
        assert!(settings.bands[0].gain_db > 0.0);
        assert!(settings.bands[9].gain_db < 0.0);
    }
}
