//! Magnitude smoothing, curve interpolation and low-frequency mode detection.

#[allow(clippy::wildcard_imports)]
use super::*;

pub(super) fn smoothed_spectrum(
    spectrum: &MagnitudeSpectrum,
) -> Result<Vec<RoomPoint>, RoomCommandError> {
    let curve = spectrum
        .normalized_log_curve(20.0, 20_000.0, MAGNITUDE_POINTS, 1_000.0)
        .ok_or_else(|| {
            RoomCommandError::new("room.import.analysis", "magnitude curve unavailable")
        })?;
    let frequencies: Vec<f64> = curve.iter().map(|(hz, _)| *hz).collect();
    let raw: Vec<f64> = curve.iter().map(|(_, db)| *db).collect();
    let smoothed = fractional_octave_smoothing(&frequencies, &raw, 6.0)
        .map_err(|error| RoomCommandError::new("room.import.analysis", error.to_string()))?;
    Ok(frequencies
        .into_iter()
        .zip(smoothed)
        .map(|(hz, db)| RoomPoint { hz, db })
        .collect())
}

pub(super) fn interpolate_curve(points: &[RoomPoint], hz: f64) -> Option<f64> {
    if points.len() < 2 || !hz.is_finite() || hz <= 0.0 {
        return None;
    }
    let first = points.first()?;
    let last = points.last()?;
    if hz < first.hz || hz > last.hz {
        return None;
    }
    if let Some(exact) = points
        .iter()
        .find(|point| (point.hz - hz).abs() < f64::EPSILON)
    {
        return Some(exact.db);
    }
    points.windows(2).find_map(|pair| {
        if hz > pair[0].hz && hz < pair[1].hz {
            let span = (pair[1].hz / pair[0].hz).ln();
            if span.abs() < f64::EPSILON {
                return Some(pair[1].db);
            }
            let t = (hz / pair[0].hz).ln() / span;
            Some(pair[0].db + (pair[1].db - pair[0].db) * t)
        } else {
            None
        }
    })
}

pub(super) fn normalize_curve(
    points: &mut [RoomPoint],
    reference_hz: f64,
) -> Result<(), RoomCommandError> {
    let reference = interpolate_curve(points, reference_hz).ok_or_else(|| {
        RoomCommandError::new(
            "room.import.analysis",
            format!("response does not cover the {reference_hz} Hz reference"),
        )
    })?;
    for point in points.iter_mut() {
        point.db -= reference;
    }
    Ok(())
}

pub(super) fn detect_modes(points: &[RoomPoint]) -> Vec<RoomMode> {
    let mut modes = Vec::new();
    for index in 6..points.len().saturating_sub(6) {
        let point = points[index];
        if point.hz > 300.0 {
            break;
        }
        let neighbours_are_lower =
            points[index - 1].db < point.db && points[index + 1].db < point.db;
        if !neighbours_are_lower {
            continue;
        }
        let shoulder = points[index - 6].db.min(points[index + 6].db);
        let prominence = point.db - shoulder;
        if prominence < 1.5 {
            continue;
        }
        // Estimate Q from the half-prominence width on the log grid.
        let half = point.db - prominence / 2.0;
        let mut low = point.hz;
        let mut high = point.hz;
        for offset in (0..=index).rev() {
            if points[offset].db <= half {
                low = points[offset].hz;
                break;
            }
        }
        for candidate in points.iter().skip(index) {
            if candidate.db <= half {
                high = candidate.hz;
                break;
            }
        }
        let bandwidth = (high - low).max(1.0);
        let q = (point.hz / bandwidth).clamp(0.5, 12.0);
        modes.push(RoomMode {
            hz: point.hz,
            gain_db: prominence,
            q,
        });
    }
    modes.sort_by(|left, right| {
        right
            .gain_db
            .partial_cmp(&left.gain_db)
            .unwrap_or(std::cmp::Ordering::Equal)
    });
    modes.truncate(6);
    modes
}
