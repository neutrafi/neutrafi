//! Rooms to design for: one from a file and any number from a seed, with the
//! limits that the app sets for each strength.

use super::*;
use crate::analysis::reference_level_db;
use nf_target::room::RoomTarget;

/// A measured room, where the correction should bring it, and its limits.
pub(super) struct Room {
    pub(super) frequencies: Vec<f64>,
    pub(super) measured: Vec<f64>,
    pub(super) target: Vec<f64>,
    pub(super) caps: FilterCaps,
}

impl Room {
    pub(super) fn design(&self) -> FilterDesign {
        design_filter(&DesignRequest {
            frequencies_hz: &self.frequencies,
            measured_db: &self.measured,
            target_db: &self.target,
            sample_rate: 48_000,
            caps: self.caps,
        })
        .expect("design")
    }

    /// How far the bands go past a limit at any frequency from `low_hz` up, in dB.
    pub(super) fn excess(&self, bands: &[RoomBand], low_hz: f64) -> f64 {
        let caps = &self.caps;
        let (usable, measured): (Vec<f64>, Vec<f64>) = self
            .frequencies
            .iter()
            .zip(&self.measured)
            .filter(|(hz, _)| (caps.min_frequency_hz..=caps.max_frequency_hz).contains(*hz))
            .unzip();
        let nulls = narrow_null_mask(
            &usable,
            &measured,
            caps.null_depth_db,
            caps.null_width_octaves,
        );
        let fine = log_frequencies(low_hz, 23_900.0, 5_000);
        let played = predicted_correction_db(bands, 48_000, &fine).unwrap();
        fine.iter()
            .zip(played)
            .map(|(hz, db)| {
                let next = usable.partition_point(|point| point < hz);
                let null = (1..usable.len()).contains(&next) && nulls[next - 1] && nulls[next];
                let inside = (caps.min_frequency_hz..=caps.max_frequency_hz).contains(hz);
                let boost = if inside && !null {
                    caps.max_boost_db
                } else {
                    SKIRT_BOOST_DB
                };
                (db - boost).max(-caps.max_cut_db - db)
            })
            .fold(f64::MIN, f64::max)
    }
}

fn centred(frequencies: &[f64], curve: impl Fn(f64) -> f64) -> Vec<f64> {
    let reference = reference_level_db(|hz| Some(curve(hz))).unwrap();
    frequencies
        .iter()
        .map(|hz| curve(*hz) - reference)
        .collect()
}

fn design_points() -> Vec<f64> {
    let mut frequencies = log_frequencies(20.0, 20_000.0, 192);
    frequencies[0] = 20.0;
    frequencies
}

/// The living room of the guide's clips, with the phone's range and the default
/// target.
pub(super) fn living_room() -> Room {
    const POINTS: [(f64, f64); 16] = [
        (20.0, -12.0),
        (32.0, -6.0),
        (50.0, -4.0),
        (63.0, 3.5),
        (80.0, 6.0),
        (100.0, 1.5),
        (160.0, -3.0),
        (200.0, -2.0),
        (315.0, 1.0),
        (500.0, -0.5),
        (1_000.0, 0.0),
        (2_000.0, 0.4),
        (4_000.0, -1.0),
        (8_000.0, -2.0),
        (16_000.0, -3.0),
        (20_000.0, -4.0),
    ];
    let frequencies = design_points();
    let response = |hz: f64| {
        let next = POINTS
            .partition_point(|(point, _)| *point < hz)
            .clamp(1, 15);
        let ((low, from), (high, to)) = (POINTS[next - 1], POINTS[next]);
        from + (to - from) * (hz / low).ln() / (high / low).ln()
    };
    Room {
        measured: centred(&frequencies, response),
        target: centred(&frequencies, |hz| RoomTarget::default().response_db(hz)),
        caps: FilterCaps {
            max_frequency_hz: 350.0,
            ..FilterCaps::default()
        },
        frequencies,
    }
}

/// Numbers from a seed, evenly spread between two bounds.
struct Seeded(u64);

impl Seeded {
    fn between(&mut self, low: f64, high: f64) -> f64 {
        // SplitMix64.
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut value = self.0;
        value = (value ^ (value >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        value = (value ^ (value >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        value ^= value >> 31;
        low + (high - low) * (value >> 11) as f64 / (1_u64 << 53) as f64
    }

    fn pick<T: Copy>(&mut self, from: &[T]) -> T {
        from[self.between(0.0, from.len() as f64) as usize]
    }
}

/// A room with 3 to 13 peaks and dips, a tilt and some ripple. The strength goes
/// round with the seed.
pub(super) fn seeded_room(seed: u64) -> Room {
    let mut random = Seeded(seed);
    let frequencies = design_points();
    let tilt = random.pick(&[0.0, 1.0]) * random.between(-1.2, 0.2);
    let bumps: Vec<(f64, f64, f64)> = (0..random.between(3.0, 14.0) as usize)
        .map(|_| {
            let octave = random.between(0.0, 9.0);
            (
                20.0 * 2.0_f64.powf(octave),
                random.between(-18.0, 12.0),
                random.between(0.06, 0.9),
            )
        })
        .collect();
    let ripple = random.between(0.0, 1.5);
    let raw: Vec<f64> = frequencies
        .iter()
        .map(|hz| {
            let bumps: f64 = bumps
                .iter()
                .map(|(centre, db, octaves)| {
                    db / (1.0 + (2.0 * (hz / centre).log2() / octaves).powi(2))
                })
                .sum();
            tilt * (hz / 1_000.0).log2() + bumps + random.between(-ripple, ripple)
        })
        .collect();
    let smooth = fractional_octave_smoothing(&frequencies, &raw, 6.0).unwrap();
    let at = |hz: f64| smooth[frequencies.partition_point(|point| *point < hz).min(191)];
    let measured = centred(&frequencies, at);
    let warm = random.pick(&[true, false]);
    let full = centred(&frequencies, |hz| match warm {
        true => RoomTarget::default().response_db(hz),
        false => 0.0,
    });
    let (max_boost_db, max_cut_db, max_bands, amount) = [
        (1.5, 6.0, 8, 0.7),
        (3.0, 12.0, 16, 1.0),
        (6.0, 12.0, 16, 1.0),
    ][seed as usize % 3];
    let (min_frequency_hz, max_frequency_hz) = [
        (20.0, 10_000.0),
        (20.0, 350.0),
        (random.between(25.0, 200.0), 10_000.0),
        (random.between(25.0, 100.0), 350.0),
        (20.0, random.between(150.0, 20_000.0)),
    ][random.between(0.0, 5.0) as usize];
    Room {
        target: measured
            .iter()
            .zip(full)
            .map(|(measured, target)| measured + amount * (target - measured))
            .collect(),
        measured,
        caps: FilterCaps {
            max_boost_db,
            max_cut_db,
            // A left and right design share the bands, and the level trim takes one.
            max_bands: random.pick(&[max_bands, max_bands / 2, max_bands / 2 - 1]),
            min_frequency_hz,
            max_frequency_hz,
            ..FilterCaps::default()
        },
        frequencies,
    }
}
