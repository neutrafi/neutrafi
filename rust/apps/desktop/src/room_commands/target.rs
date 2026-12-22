//! Room target catalog, curves and house-curve import and export.

#[allow(clippy::wildcard_imports)]
use super::*;

/// Every room target card, add-on and overlay, in display order.
#[tauri::command]
pub fn room_target_catalog() -> Vec<nf_target::room::CurveInfo> {
    nf_target::room::catalog().to_vec()
}

/// The room target response in dB on 96 log-spaced points from 20 Hz to
/// 20 kHz, with 0 dB where measured curves have it.
#[tauri::command]
pub fn room_target_curve(room_target: RoomTargetSpec) -> Result<Vec<RoomPoint>, RoomCommandError> {
    room_target
        .validate()
        .map_err(|error| RoomCommandError::new("room.target.invalid", error.to_string()))?;
    let curve = centred(|hz| room_target.response_db(hz));
    Ok((0..96)
        .map(|index| {
            let hz = 20.0 * 1_000f64.powf(index as f64 / 95.0);
            RoomPoint { hz, db: curve(hz) }
        })
        .collect())
}

/// Parse a REW house curve or CSV file into a custom room target curve.
#[tauri::command]
pub fn room_target_parse_curve(text: String) -> Result<CustomCurve, RoomCommandError> {
    parse_curve_text(&text).map_err(|error| match error {
        CurveFileError::Line { line, .. } => {
            RoomCommandError::line("room.target.curve", line, error.to_string())
        }
        error => RoomCommandError::new("room.target.curve", error.to_string()),
    })
}

/// A custom room target curve as REW house-curve text.
#[tauri::command]
pub fn room_target_export_curve(curve: CustomCurve) -> Result<String, RoomCommandError> {
    curve
        .validate()
        .map_err(|error| RoomCommandError::new("room.target.curve", error.to_string()))?;
    Ok(curve.to_rew_text())
}

/// A target moved so that its [`nf_room::reference_level_db`] is 0 dB, like that
/// of the measured curves it is compared with. Its own 0 dB is at 1 kHz.
pub(super) fn centred(target: impl Fn(f64) -> f64) -> impl Fn(f64) -> f64 {
    let reference = nf_room::reference_level_db(|hz| Some(target(hz))).unwrap_or(0.0);
    move |hz| target(hz) - reference
}

/// Room targets never carry the headphone ear-gain bell.
pub(super) const ROOM_TARGET_SHAPE: TargetShape = TargetShape { ear_gain_db: 0.0 };

/// Room target response in dB at one frequency.
pub(super) fn room_target_db(target: &TargetParams, frequency_hz: f64) -> f64 {
    nf_target::response_db_with_shape(target, &ROOM_TARGET_SHAPE, frequency_hz)
}
