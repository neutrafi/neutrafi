// ---------------------------------------------------------------------------
// Level mapping
// ---------------------------------------------------------------------------

/// Shared perceptual taper for every dB-scaled control
/// (`-128 + 128 * sqrt(position)`):
/// `dB = min_db * (1 - sqrt(level))`. Level 0 is `min_db`, level 1 is 0 dB;
/// nothing ever maps above 0 dB.
pub fn level_to_db(level: f32, min_db: f64) -> f64 {
    let level = f64::from(level.clamp(0.0, 1.0));
    min_db * (1.0 - level.sqrt())
}

/// Inverse of [`level_to_db`], clamped to 0..1.
pub fn db_to_level(db: f64, min_db: f64) -> f32 {
    if min_db >= 0.0 {
        return if db >= 0.0 { 1.0 } else { 0.0 };
    }
    let root = (1.0 - db / min_db).clamp(0.0, 1.0);
    (root * root) as f32
}

/// How a raw 16-bit control value maps to a 0..1 level.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Scale {
    /// Audient monitor node: `raw = (int16)(-32768 + 32767 * level)`. Kept
    /// linear because the user's own tool writes the node this way.
    VendorLinear,
    /// Signed 1/256 dB (UAC Feature Unit). Tapered over `min..0 dB`; `max`
    /// above 0 dB is never used.
    Decibel { min: i16, max: i16 },
}

/// Level (0..1) to raw control value. None for a non-finite level.
/// Out-of-range levels clamp to 0..1.
pub fn encode(scale: Scale, level: f32) -> Option<i16> {
    if !level.is_finite() {
        return None;
    }
    let level = level.clamp(0.0, 1.0);
    Some(match scale {
        // Truncating cast on purpose: matches the `(int16)` the reference tool uses.
        Scale::VendorLinear => (-32768.0 + 32767.0 * f64::from(level)) as i16,
        Scale::Decibel { min, max } => {
            if level <= 0.0 {
                min
            } else {
                let db = level_to_db(level, f64::from(min) / 256.0);
                ((db * 256.0).round() as i16).max(min).min(max.min(0))
            }
        }
    })
}

/// Raw control value to level (0..1).
pub fn decode(scale: Scale, raw: i16) -> f32 {
    match scale {
        Scale::VendorLinear => ((f64::from(raw) + 32768.0) / 32767.0).clamp(0.0, 1.0) as f32,
        Scale::Decibel { min, .. } => {
            if raw <= min {
                0.0
            } else {
                db_to_level(f64::from(raw) / 256.0, f64::from(min) / 256.0)
            }
        }
    }
}
