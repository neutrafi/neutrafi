use super::ImportError;
use nf_profile::{
    CorrectionGainCap, ResponsePoint, MAX_CORRECTION_POINTS, MAX_RESPONSE_FREQ_HZ,
    MIN_RESPONSE_FREQ_HZ,
};

pub(crate) fn push_point(
    points: &mut Vec<ResponsePoint>,
    lines: &mut Vec<usize>,
    line: usize,
    frequency: f64,
    gain: f64,
) -> Result<(), ImportError> {
    push_point_allow_raw(points, lines, line, frequency, gain)?;
    if !CorrectionGainCap::Headphone.contains(gain as f32) {
        return Err(ImportError::line(
            line,
            format!(
                "gain {gain} dB is outside the {}",
                CorrectionGainCap::Headphone
            ),
        ));
    }
    Ok(())
}

pub(crate) fn push_point_allow_raw(
    points: &mut Vec<ResponsePoint>,
    lines: &mut Vec<usize>,
    line: usize,
    frequency: f64,
    gain: f64,
) -> Result<(), ImportError> {
    if frequency < MIN_RESPONSE_FREQ_HZ as f64 || frequency > MAX_RESPONSE_FREQ_HZ as f64 {
        return Err(ImportError::line(
            line,
            format!(
                "frequency {frequency} Hz is outside {}..{} Hz",
                MIN_RESPONSE_FREQ_HZ, MAX_RESPONSE_FREQ_HZ
            ),
        ));
    }
    if let Some(previous) = points.last() {
        if frequency <= previous.hz as f64 {
            return Err(ImportError::line(
                line,
                format!(
                    "frequencies must be strictly increasing (previous {} Hz, got {frequency} Hz)",
                    previous.hz
                ),
            ));
        }
    }
    points.push(ResponsePoint {
        hz: frequency as f32,
        db: gain as f32,
    });
    lines.push(line);
    Ok(())
}

pub(crate) fn validate_point_count(points: &[ResponsePoint]) -> Result<(), ImportError> {
    if points.len() < 2 || points.len() > MAX_CORRECTION_POINTS {
        return Err(ImportError::Message(format!(
            "response table needs between 2 and {MAX_CORRECTION_POINTS} points (got {})",
            points.len()
        )));
    }
    Ok(())
}

pub(crate) fn validate_points(
    points: &[ResponsePoint],
    lines: &[usize],
) -> Result<(), ImportError> {
    validate_point_count(points)?;
    for (index, point) in points.iter().enumerate() {
        if !CorrectionGainCap::Headphone.contains(point.db) {
            let line = lines.get(index).copied().unwrap_or(1);
            if !point.db.is_finite() {
                return Err(ImportError::line(
                    line,
                    format!("gain {} dB is not finite", point.db),
                ));
            }
            return Err(ImportError::line(
                line,
                format!(
                    "gain {} dB is outside the {}",
                    point.db,
                    CorrectionGainCap::Headphone
                ),
            ));
        }
    }
    Ok(())
}

pub(crate) fn interpolate_points(points: &[ResponsePoint], frequency: f64) -> Option<f64> {
    if points.len() < 2 {
        return None;
    }
    let first = points.first()?;
    let last = points.last()?;
    if frequency < first.hz as f64 || frequency > last.hz as f64 {
        return None;
    }
    for point in points {
        if (point.hz as f64 - frequency).abs() < 1e-6 {
            return Some(point.db as f64);
        }
    }
    for pair in points.windows(2) {
        let (low, high) = (pair[0], pair[1]);
        if frequency >= low.hz as f64 && frequency <= high.hz as f64 {
            let span = (high.hz as f64 / low.hz as f64).ln();
            if span.abs() < f64::EPSILON {
                return Some(high.db as f64);
            }
            let t = (frequency / low.hz as f64).ln() / span;
            return Some(low.db as f64 + (high.db as f64 - low.db as f64) * t);
        }
    }
    None
}

#[cfg(test)]
mod tests;
