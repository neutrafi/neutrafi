//! Volume-aware Night add-on: two shelves whose gains grow as the listening
//! volume drops. Built on the control thread like every other correction band;
//! the audio thread only ever sees the finished bank.

use nf_eq::{Channel, FilterKind, ParametricBand};

/// Bass shelf gain at full Night strength, in dB (plan §10).
pub const NIGHT_BASS_DB: f32 = 5.0;
/// Bass shelf corner in Hz, matching the room target library.
pub const NIGHT_BASS_HZ: f32 = 150.0;
/// Treble shelf gain at full Night strength, in dB (plan §10).
pub const NIGHT_TREBLE_DB: f32 = 1.5;
/// Treble shelf corner in Hz, matching the room target library.
pub const NIGHT_TREBLE_HZ: f32 = 8_000.0;
/// Shelf Q.
pub const NIGHT_SHELF_Q: f32 = 0.707;
/// Listening volume where Night reaches full strength, in dB below full scale.
pub const NIGHT_FULL_AT_DB: f32 = -20.0;
/// Number of strength steps between off and full.
pub const NIGHT_STEPS: f32 = 20.0;
/// Shelves the Night add-on adds to a correction cascade.
pub const NIGHT_STAGES: usize = 2;

/// Night strength 0..=1 for a volume level (0..=1, linear amplitude): 0 at full
/// volume, 1 at −20 dB and below, linear in dB between, in 1/20 steps.
/// A non-finite level counts as full volume (no boost).
pub fn night_strength(volume_level: f32) -> f32 {
    if !volume_level.is_finite() {
        return 0.0;
    }
    if volume_level <= 0.0 {
        return 1.0;
    }
    let volume_db = 20.0 * volume_level.min(1.0).log10();
    let raw = (volume_db / NIGHT_FULL_AT_DB).clamp(0.0, 1.0);
    (raw * NIGHT_STEPS).round() / NIGHT_STEPS
}

/// The two Night shelves for the user's `amount` (0..=1) at `volume_level`,
/// or `None` when Night adds nothing.
pub fn night_bands(amount: f32, volume_level: f32) -> Option<[ParametricBand; NIGHT_STAGES]> {
    if !amount.is_finite() || amount <= 0.0 {
        return None;
    }
    let scale = amount.min(1.0) * night_strength(volume_level);
    if scale <= 0.0 {
        return None;
    }
    Some([
        ParametricBand {
            enabled: true,
            kind: FilterKind::LowShelf,
            frequency_hz: NIGHT_BASS_HZ,
            gain_db: NIGHT_BASS_DB * scale,
            q: NIGHT_SHELF_Q,
            channel: Channel::Both,
        },
        ParametricBand {
            enabled: true,
            kind: FilterKind::HighShelf,
            frequency_hz: NIGHT_TREBLE_HZ,
            gain_db: NIGHT_TREBLE_DB * scale,
            q: NIGHT_SHELF_Q,
            channel: Channel::Both,
        },
    ])
}

#[cfg(test)]
mod tests {
    use super::*;

    fn level_at_db(db: f32) -> f32 {
        10f32.powf(db / 20.0)
    }

    #[test]
    fn strength_follows_volume_in_steps() {
        assert_eq!(night_strength(1.0), 0.0);
        assert_eq!(night_strength(level_at_db(-20.0)), 1.0);
        assert_eq!(night_strength(level_at_db(-35.0)), 1.0);
        assert_eq!(night_strength(0.0), 1.0);
        assert!((night_strength(level_at_db(-10.0)) - 0.5).abs() < 1e-6);
        assert!((night_strength(level_at_db(-10.4)) - 0.5).abs() < 1e-6);
        assert!((night_strength(level_at_db(-10.6)) - 0.55).abs() < 1e-6);
        assert_eq!(night_strength(f32::NAN), 0.0);
    }

    #[test]
    fn bands_scale_with_amount_and_volume() {
        assert!(night_bands(0.0, 0.0).is_none());
        assert!(night_bands(1.0, 1.0).is_none());
        let full = night_bands(1.0, level_at_db(-20.0)).expect("full");
        assert_eq!(full[0].kind, FilterKind::LowShelf);
        assert!((full[0].gain_db - 5.0).abs() < 1e-6);
        assert_eq!(full[1].kind, FilterKind::HighShelf);
        assert!((full[1].gain_db - 1.5).abs() < 1e-6);
        let half = night_bands(0.5, level_at_db(-20.0)).expect("half");
        assert!((half[0].gain_db - 2.5).abs() < 1e-6);
        assert!((half[1].gain_db - 0.75).abs() < 1e-6);
    }
}
