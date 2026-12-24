//! Magnitude smoothing, curve interpolation and low-frequency mode detection.

#[allow(clippy::wildcard_imports)]
use super::*;

/// Points and smoothing of the curve that shows narrow dips.
const FINE: (usize, f64) = (480, 24.0);

/// Narrow dips, as ranges in Hz.
type Nulls = Vec<(f64, f64)>;

pub(super) fn smoothed_spectrum(
    spectrum: &MagnitudeSpectrum,
) -> Result<Vec<RoomPoint>, RoomCommandError> {
    spectrum_curve(spectrum, MAGNITUDE_POINTS, 6.0)
}

/// The curve to find the dips of [`smoothed_spectrum`] on.
pub(super) fn fine_spectrum(
    spectrum: &MagnitudeSpectrum,
) -> Result<Vec<RoomPoint>, RoomCommandError> {
    spectrum_curve(spectrum, FINE.0, FINE.1)
}

/// The narrow dips of a fine curve, which the correction must not fill.
pub(super) fn find_nulls(fine: &[RoomPoint]) -> Nulls {
    let (hz, db): (Vec<f64>, Vec<f64>) = fine.iter().map(|point| (point.hz, point.db)).unzip();
    nf_room::narrow_nulls(&hz, &db, &FilterCaps::default())
}

fn spectrum_curve(
    spectrum: &MagnitudeSpectrum,
    points: usize,
    fraction: f64,
) -> Result<Vec<RoomPoint>, RoomCommandError> {
    let curve = spectrum
        .smoothed_log_curve(20.0, 20_000.0, points, fraction)
        .ok_or_else(|| {
            RoomCommandError::new("room.import.analysis", "magnitude curve unavailable")
        })?;
    let mut points: Vec<RoomPoint> = curve
        .into_iter()
        .map(|(hz, db)| RoomPoint { hz, db })
        .collect();
    normalize_curve(&mut points)?;
    Ok(points)
}

/// The same curve from the points of a file, and its narrow dips. They can be
/// thousands of points with one spacing in Hz, which would leave the design few
/// to go by in the bass.
pub(super) fn smoothed_file(
    points: &[RoomPoint],
) -> Result<(Vec<RoomPoint>, Nulls), RoomCommandError> {
    let points: Vec<(f64, f64)> = points.iter().map(|point| (point.hz, point.db)).collect();
    let curve = |count, fraction| {
        nf_room::smoothed_file_curve(&points, 20.0, 20_000.0, count, fraction)
            .ok_or_else(no_reference)
    };
    let to_points = |curve: Vec<(f64, f64)>| -> Vec<RoomPoint> {
        curve
            .into_iter()
            .map(|(hz, db)| RoomPoint { hz, db })
            .collect()
    };
    let smooth = curve(MAGNITUDE_POINTS, 6.0)?;
    let mut nulls = find_nulls(&to_points(curve(FINE.0, FINE.1)?));
    // The file itself can be smoothed, so that no fine curve shows its dips.
    let (hz, db): (Vec<f64>, Vec<f64>) = smooth.iter().copied().unzip();
    nulls.extend(nf_room::smeared_nulls(&hz, &db, &FilterCaps::default()));
    Ok((to_points(smooth), nulls))
}

fn no_reference() -> RoomCommandError {
    RoomCommandError::new(
        "room.import.analysis",
        "response does not cover the 1000 Hz reference",
    )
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

/// Move a curve so that its [`nf_room::reference_level_db`] is 0 dB. A curve
/// without 1 kHz, the middle of that band, is refused and stays as it is.
pub(super) fn normalize_curve(points: &mut [RoomPoint]) -> Result<(), RoomCommandError> {
    let reference = interpolate_curve(points, 1_000.0)
        .and_then(|_| nf_room::reference_level_db(|hz| interpolate_curve(points, hz)))
        .ok_or_else(no_reference)?;
    // Doing it twice changes nothing, not even by rounding.
    if reference.abs() > 1e-9 {
        for point in points.iter_mut() {
            point.db -= reference;
        }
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
