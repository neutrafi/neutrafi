//! Point ids, resume hints, record conversion and small formatting helpers.

#[allow(clippy::wildcard_imports)]
use super::*;

/// Stable point id for the `index`th position (zero-based).
pub(super) fn point_id(index: usize) -> String {
    format!("pt_{:03}", index + 1)
}

/// 1-based index of the first position without a recording (or the end).
pub(super) fn next_point_index(point_count: usize, captured: &[String]) -> u32 {
    (0..point_count)
        .find(|&index| !captured.iter().any(|id| *id == point_id(index)))
        .map_or(point_count, |index| index + 1) as u32
}

pub(super) fn resume_hint_for(
    survey_id: &str,
    points: &[SurveyPoint],
    active: bool,
) -> SurveyResume {
    let captured_point_ids: Vec<String> = points
        .iter()
        .filter(|point| point.captured)
        .map(|point| point.id.clone())
        .collect();
    SurveyResume {
        survey_id: survey_id.to_string(),
        point_index: next_point_index(points.len(), &captured_point_ids),
        point_count: points.len() as u32,
        captured_point_ids,
        active,
    }
}

/// Position summary rebuilt from a restored recording. The upload SHA-256 and
/// capture time come from the sidecar when it has them; older recordings
/// leave them empty.
pub(super) fn capture_record_from_summary(
    summary: &CaptureSummary,
    survey_id: &str,
) -> CaptureRecord {
    CaptureRecord {
        point_id: summary.point_id.clone(),
        sample_count: summary.samples,
        sha256: summary.upload_sha256.clone().unwrap_or_default(),
        snr_db: summary.snr_db,
        direct_delay_samples: summary
            .direct_delay_ms
            .map(|ms| ms * f64::from(summary.sample_rate) / 1_000.0),
        onset_delay_samples: None,
        drift_ppm: summary.drift_ppm,
        drift_ms: None,
        warning: summary.drift_warning.clone(),
        playback_start_host_time_ns: None,
        ir_path: Some(format!("room/{survey_id}/ir/{}.wav", summary.point_id)),
        ir_sha256: None,
        analysis_id: None,
        captured_at_ms: summary.captured_at_ms.unwrap_or(0),
    }
}

pub(super) fn unix_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_millis() as u64)
        .unwrap_or_default()
}

pub(super) fn cardinal(direction_deg: f64) -> &'static str {
    match (((direction_deg + 45.0) / 90.0).floor() as i64).rem_euclid(4) {
        0 => "north",
        1 => "east",
        2 => "south",
        _ => "west",
    }
}

pub(super) fn response_preview(spectrum: Option<&MagnitudeSpectrum>) -> Option<Vec<ResponsePoint>> {
    let spectrum = spectrum?;
    let curve = spectrum.smoothed_log_curve(60.0, 16_000.0, 24, 3.0, 1_000.0)?;
    let points: Vec<ResponsePoint> = curve
        .into_iter()
        .map(|(frequency_hz, spl_db)| ResponsePoint {
            frequency_hz,
            spl_db: spl_db.clamp(-160.0, 160.0),
        })
        .collect();
    (!points.is_empty()).then_some(points)
}
