//! Capture handles, timestamps and the preview curve.

#[allow(clippy::wildcard_imports)]
use super::*;

/// Build the opaque handle for a capture.
pub fn make_handle(survey_id: &str, point_id: &str, channel: CaptureChannel) -> String {
    format!("{survey_id}/{point_id}/{}", channel.as_str())
}

/// Current Unix time in milliseconds.
pub(super) fn now_unix_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|duration| duration.as_millis() as u64)
        .unwrap_or_default()
}

pub(super) fn amplitude_db(amplitude: f64) -> f64 {
    20.0 * amplitude.max(1e-12).log10()
}

pub(super) fn preview_curve(
    spectrum: &nf_room::MagnitudeSpectrum,
) -> Result<Vec<CapturePreviewPoint>, CaptureStoreError> {
    let curve = spectrum
        .normalized_log_curve(20.0, 20_000.0, PREVIEW_POINTS, 1_000.0)
        .ok_or_else(|| {
            CaptureStoreError::Invalid(
                "preview".to_string(),
                "magnitude preview unavailable".to_string(),
            )
        })?;
    let frequencies: Vec<f64> = curve.iter().map(|(hz, _)| *hz).collect();
    let raw: Vec<f64> = curve.iter().map(|(_, db)| *db).collect();
    let smoothed = fractional_octave_smoothing(&frequencies, &raw, 6.0).map_err(|error| {
        CaptureStoreError::Invalid("preview".to_string(), format!("smoothing failed: {error}"))
    })?;
    Ok(frequencies
        .into_iter()
        .zip(smoothed)
        .map(|(hz, db)| CapturePreviewPoint { hz, db })
        .collect())
}
