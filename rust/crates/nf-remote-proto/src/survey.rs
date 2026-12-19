use super::{
    invalid, validate_finite, validate_message_id, validate_point, GuidanceAction, PointStatus,
    ProtocolError, SurveyEndReason, SurveyRole,
};
use serde::{Deserialize, Serialize};

/// `survey_join`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SurveyJoin {
    /// Optional when the desktop has exactly one active survey.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub survey_id: Option<String>,
    /// Only `phone_mic` in v1.
    pub role: SurveyRole,
}

impl SurveyJoin {
    pub(crate) fn validate(&self) -> Result<(), ProtocolError> {
        if let Some(id) = &self.survey_id {
            validate_message_id(id)?;
        }
        Ok(())
    }
}

/// `survey_leave`. Empty payload. The phone leaves whichever survey it joined;
/// additive in wire v1. An older desktop answers `unknown_message`, and the
/// desktop learns of the leave when the connection closes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SurveyLeave {}

/// Server position guidance.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PositionGuidance {
    /// Survey id.
    pub survey_id: String,
    /// 1-based current point.
    pub point_index: u32,
    /// Total points.
    pub point_count: u32,
    /// Point the phone should move to or capture.
    pub next_point: MapPoint,
    /// Top-down room map.
    pub map: SurveyMap,
    /// Current uncertainty.
    pub uncertainty: Uncertainty,
    /// Imperative movement instruction.
    pub guidance: Guidance,
    /// Live level, when the desktop already has a stream.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub level: Option<LevelReading>,
}

impl PositionGuidance {
    pub(crate) fn validate(&self) -> Result<(), ProtocolError> {
        validate_message_id(&self.survey_id)?;
        if self.point_count == 0 || self.point_index == 0 || self.point_index > self.point_count {
            return Err(invalid("pointIndex", "must be within 1..=pointCount"));
        }
        self.next_point.validate()?;
        self.map.validate()?;
        validate_finite("uncertainty.radiusM", self.uncertainty.radius_m, 0.0, 10.0)?;
        if let Some(improved) = self.uncertainty.improved_pct {
            validate_finite("uncertainty.improvedPct", improved, -100.0, 100.0)?;
        }
        if self.guidance.text.is_empty() || self.guidance.text.len() > 160 {
            return Err(invalid("guidance.text", "must be 1..=160 characters"));
        }
        if let Some(deg) = self.guidance.direction_deg {
            validate_finite("guidance.directionDeg", deg, 0.0, 360.0)?;
        }
        if let Some(m) = self.guidance.distance_m {
            validate_finite("guidance.distanceM", m, 0.0, 100.0)?;
        }
        if let Some(level) = &self.level {
            validate_finite("level.dbfs", level.dbfs, -160.0, 12.0)?;
            validate_finite("level.snrDb", level.snr_db, 0.0, 120.0)?;
        }
        Ok(())
    }
}

/// Top-down room plan in metres (+x right, +y down).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SurveyMap {
    /// Room width.
    pub width_m: f64,
    /// Room height.
    pub height_m: f64,
    /// Speaker markers.
    pub speakers: Vec<MapSpeaker>,
    /// Listening seat.
    pub seat: MapSeat,
    /// Captured/pending/current points.
    pub points: Vec<MapPoint>,
}

impl SurveyMap {
    pub(crate) fn validate(&self) -> Result<(), ProtocolError> {
        validate_finite("map.widthM", self.width_m, 0.1, 1000.0)?;
        validate_finite("map.heightM", self.height_m, 0.1, 1000.0)?;
        if self.speakers.len() > 64 || self.points.len() > 64 {
            return Err(invalid("map", "has more than 64 markers"));
        }
        for speaker in &self.speakers {
            speaker.validate()?;
        }
        validate_finite("map.seat.xM", self.seat.x_m, 0.0, 1000.0)?;
        validate_finite("map.seat.yM", self.seat.y_m, 0.0, 1000.0)?;
        for point in &self.points {
            point.validate()?;
        }
        Ok(())
    }
}

/// Speaker marker on the map.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MapSpeaker {
    /// Stable id.
    pub id: String,
    /// Short label (`L`, `R`, …).
    pub label: String,
    /// X position in metres.
    pub x_m: f64,
    /// Y position in metres.
    pub y_m: f64,
}

impl MapSpeaker {
    pub(crate) fn validate(&self) -> Result<(), ProtocolError> {
        validate_point(&self.id, &self.label, self.x_m, self.y_m)
    }
}

/// Listening-seat marker.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MapSeat {
    /// X position in metres.
    pub x_m: f64,
    /// Y position in metres.
    pub y_m: f64,
}

/// Survey point marker.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MapPoint {
    /// Stable point id.
    pub id: String,
    /// Short label.
    pub label: String,
    /// X position in metres.
    pub x_m: f64,
    /// Y position in metres.
    pub y_m: f64,
    /// Capture state.
    pub status: PointStatus,
    /// Position uncertainty radius, when known.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub uncertainty_radius_m: Option<f64>,
}

impl MapPoint {
    pub(crate) fn validate(&self) -> Result<(), ProtocolError> {
        validate_point(&self.id, &self.label, self.x_m, self.y_m)?;
        if let Some(radius) = self.uncertainty_radius_m {
            validate_finite("uncertaintyRadiusM", radius, 0.0, 10.0)?;
        }
        Ok(())
    }
}

/// Uncertainty value in metres.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Uncertainty {
    /// Radius in metres.
    pub radius_m: f64,
    /// Improvement from the previous capture, in percent.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub improved_pct: Option<f64>,
}

/// Movement instruction.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Guidance {
    /// What the user should do.
    pub action: GuidanceAction,
    /// Clockwise angle from map north, when moving.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub direction_deg: Option<f64>,
    /// Distance in metres, when moving.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub distance_m: Option<f64>,
    /// Imperative copy.
    pub text: String,
}

/// Live level reading.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LevelReading {
    /// Input level in dBFS.
    pub dbfs: f64,
    /// Signal-to-noise estimate in dB.
    pub snr_db: f64,
    /// Whether the input clips.
    pub clipping: bool,
}

/// `survey_ended`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SurveyEnded {
    /// Survey id.
    pub survey_id: String,
    /// Why it ended.
    pub reason: SurveyEndReason,
}

impl SurveyEnded {
    pub(crate) fn validate(&self) -> Result<(), ProtocolError> {
        validate_message_id(&self.survey_id)
    }
}
