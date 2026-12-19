//! Room design entry points: caps, target resolution and the design command.

#[allow(clippy::wildcard_imports)]
use super::*;

pub(super) fn design_error(error: nf_room::DesignError) -> RoomCommandError {
    let code = match &error {
        nf_room::DesignError::InvalidCaps => "room.design.caps",
        _ => "room.design",
    };
    RoomCommandError::new(code, error.to_string())
}

pub(super) fn max_fit_error(target: &[RoomPoint], corrected: &[RoomPoint]) -> f64 {
    target
        .iter()
        .zip(corrected.iter())
        .filter(|(point, _)| point.hz >= 20.0 && point.hz <= 10_000.0)
        .map(|(target, corrected)| (target.db - corrected.db).abs())
        .fold(0.0, f64::max)
}

pub(super) fn deviation(summary: nf_room::DeviationMetrics) -> RoomDeviation {
    RoomDeviation {
        rms_20_200_db: summary.rms_20_200_db,
        rms_200_10k_db: summary.rms_200_10k_db,
        rms_100_300_db: summary.rms_100_300_db,
        max_abs_db: summary.max_abs_db,
    }
}

/// What the designer works from: a cached analysis or bare magnitude points.
pub(super) struct DesignInput {
    pub(super) analysis_id: String,
    pub(super) sample_rate: u32,
    pub(super) points: Vec<RoomPoint>,
    pub(super) analysis: Option<RoomAnalysis>,
}

#[cfg(test)]
pub(super) fn design_blocking(
    analysis_id: Option<String>,
    magnitude: Option<Vec<RoomPoint>>,
    target: TargetParams,
    caps: Option<RoomCapsInput>,
    correct_level: bool,
    align_arrival: Option<bool>,
    room_target: Option<RoomTargetSpec>,
) -> Result<RoomDesignResult, RoomCommandError> {
    design_blocking_with(
        analysis_id,
        magnitude,
        DesignOptions {
            target,
            caps,
            correct_level,
            align_arrival,
            room_target,
            fit_magnitude: false,
            channel_selection: None,
        },
    )
}

/// Options shared by every room design entry point.
pub(super) struct DesignOptions {
    pub(super) target: TargetParams,
    pub(super) caps: Option<RoomCapsInput>,
    pub(super) correct_level: bool,
    pub(super) align_arrival: Option<bool>,
    pub(super) room_target: Option<RoomTargetSpec>,
    pub(super) fit_magnitude: bool,
    pub(super) channel_selection: Option<String>,
}

pub(super) fn design_blocking_with(
    analysis_id: Option<String>,
    magnitude: Option<Vec<RoomPoint>>,
    options: DesignOptions,
) -> Result<RoomDesignResult, RoomCommandError> {
    let (analysis_id, sample_rate, points, analysis) = match analysis_id {
        Some(id) => {
            let guard = lock_cache()?;
            let cached = guard.get(&id).ok_or_else(|| {
                RoomCommandError::new(
                    "room.design.no_analysis",
                    format!("analysis `{id}` is not cached; import or simulate again"),
                )
            })?;
            (
                id,
                cached.sample_rate,
                cached.summary.magnitude.clone(),
                Some(cached.summary.clone()),
            )
        }
        None => {
            let points = magnitude.ok_or_else(|| {
                RoomCommandError::new(
                    "room.design.no_analysis",
                    "provide `analysisId` or `magnitude` points",
                )
            })?;
            (String::new(), DEFAULT_SAMPLE_RATE, points, None)
        }
    };
    design_from_input_with(
        DesignInput {
            analysis_id,
            sample_rate,
            points,
            analysis,
        },
        options,
    )
}

pub(super) fn design_from_input(
    input: DesignInput,
    target: TargetParams,
    caps: Option<RoomCapsInput>,
    correct_level: bool,
    align_arrival: Option<bool>,
    room_target: Option<RoomTargetSpec>,
) -> Result<RoomDesignResult, RoomCommandError> {
    design_from_input_with(
        input,
        DesignOptions {
            target,
            caps,
            correct_level,
            align_arrival,
            room_target,
            fit_magnitude: false,
            channel_selection: None,
        },
    )
}

/// Arguments of `room_design`, sent by the UI as one `request` object.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RoomDesignCommand {
    pub analysis_id: Option<String>,
    pub magnitude: Option<Vec<RoomPoint>>,
    pub target: TargetParams,
    pub caps: Option<RoomCapsInput>,
    pub correct_level: Option<bool>,
    pub align_arrival: Option<bool>,
    pub room_target: Option<RoomTargetSpec>,
    pub fit_magnitude: Option<bool>,
    pub channel_selection: Option<String>,
}

/// Design a peaking-IIR correction from a cached analysis or explicit points.
/// `room_target` picks a room target card; without it the legacy `target` curve is used.
#[tauri::command]
pub async fn room_design(request: RoomDesignCommand) -> Result<RoomDesignResult, RoomCommandError> {
    tauri::async_runtime::spawn_blocking(move || {
        design_blocking_with(
            request.analysis_id,
            request.magnitude,
            DesignOptions {
                target: request.target,
                caps: request.caps,
                correct_level: request.correct_level.unwrap_or(false),
                align_arrival: request.align_arrival,
                room_target: request.room_target,
                fit_magnitude: request.fit_magnitude.unwrap_or(false),
                channel_selection: request.channel_selection,
            },
        )
    })
    .await
    .map_err(|error| RoomCommandError::internal(format!("worker failed: {error}")))?
}
