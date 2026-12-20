use super::{
    ProfileError, ResponsePoint, MAX_CORRECTION_POINTS, MAX_RESPONSE_FREQ_HZ,
    MAX_ROOM_CORRECTION_BOOST_DB, MIN_RESPONSE_FREQ_HZ, MIN_ROOM_CORRECTION_GAIN_DB,
};
use std::path::Path;

pub(crate) fn validate_sha256(field: &'static str, value: &str) -> Result<(), ProfileError> {
    if value.len() == 64 && value.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        Ok(())
    } else {
        Err(ProfileError::InvalidSha256 {
            field,
            value: value.to_string(),
        })
    }
}

pub(crate) fn validate_gain(index: usize, value: f32) -> Result<(), ProfileError> {
    if !(MIN_ROOM_CORRECTION_GAIN_DB..=MAX_ROOM_CORRECTION_BOOST_DB).contains(&value) {
        return Err(ProfileError::CorrectionBandGainOutOfRange { index, value });
    }
    Ok(())
}

pub(crate) fn validate_points(points: &[ResponsePoint]) -> Result<(), ProfileError> {
    if points.len() < 2 || points.len() > MAX_CORRECTION_POINTS {
        return Err(ProfileError::InvalidPointCount(points.len()));
    }
    for (index, point) in points.iter().enumerate() {
        if !point.hz.is_finite()
            || !(MIN_RESPONSE_FREQ_HZ..=MAX_RESPONSE_FREQ_HZ).contains(&point.hz)
        {
            return Err(ProfileError::InvalidPointFrequency {
                index,
                value: point.hz,
            });
        }
        if index > 0 {
            let previous = points[index - 1].hz;
            if point.hz <= previous {
                return Err(ProfileError::NonMonotonicPoints {
                    index,
                    previous,
                    value: point.hz,
                });
            }
        }
        if !point.db.is_finite()
            || point.db < MIN_ROOM_CORRECTION_GAIN_DB
            || point.db > MAX_ROOM_CORRECTION_BOOST_DB
        {
            return Err(ProfileError::PointGainOutOfRange {
                index,
                value: point.db,
            });
        }
    }
    Ok(())
}

pub(crate) fn is_absolute_or_prefixed(path: &str) -> bool {
    if Path::new(path).is_absolute() || path.starts_with('/') || path.starts_with('\\') {
        return true;
    }
    let bytes = path.as_bytes();
    bytes.len() >= 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':'
}
