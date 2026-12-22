use super::*;
use crate::analysis::fractional_octave_smoothing;
use crate::analysis::{log_frequencies, magnitude_spectrum};
use crate::image_source::{ShoeboxDimensions, ShoeboxRoom, Vec3};
use nf_eq::{BiquadCoeffs, FilterKind};
use nf_target::{response_db, TargetParams};
use proptest::prelude::*;

mod rooms;
use rooms::{living_room, seeded_room};

/// How far the summed bands may go past a limit before it is a broken promise.
const TOLERANCE_DB: f64 = 0.1;

fn synthetic_room_response(fs: u32) -> (Vec<f64>, Vec<f64>, Vec<f64>) {
    let room = ShoeboxRoom::with_rt60(
        ShoeboxDimensions::new(5.0, 4.0, 3.0),
        0.4,
        Vec3::new(1.5, 1.2, 1.1),
        Vec3::new(3.2, 2.4, 1.4),
        fs,
    )
    .unwrap();
    let ir = room.simulate().unwrap();
    let spectrum = magnitude_spectrum(&ir, fs).unwrap();
    let curve = spectrum
        .normalized_log_curve(20.0, 20_000.0, 480, 1_000.0)
        .unwrap();
    let freqs: Vec<f64> = curve.iter().map(|(hz, _)| *hz).collect();
    let raw: Vec<f64> = curve.iter().map(|(_, db)| *db).collect();
    let measured = fractional_octave_smoothing(&freqs, &raw, 3.0).unwrap();
    let target_params = TargetParams {
        bass_db: 3.0,
        tilt_db_at_20k: -3.0,
        treble_db: 0.0,
    };
    let target: Vec<f64> = freqs
        .iter()
        .map(|hz| response_db(&target_params, *hz))
        .collect();
    (freqs, measured, target)
}

#[test]
fn design_reduces_one_third_octave_deviation_by_thirty_percent() {
    let (freqs, measured, target) = synthetic_room_response(48_000);
    let before = deviation_metrics(&freqs, &measured, &target).unwrap();
    let request = DesignRequest::new(&freqs, &measured, &target, 48_000);
    let design = design_filter(&request).unwrap();
    let after = design.deviation;
    assert!(
        after.rms_100_300_db <= before.rms_100_300_db * 0.70,
        "before {:?} after {:?}",
        before.rms_100_300_db,
        after.rms_100_300_db
    );
    assert!(!design.bands.is_empty());
    assert!(design.bands.len() <= 16);
    for band in &design.bands {
        assert!(band.gain_db >= -12.0 - 1e-6 && band.gain_db <= 6.0 + 1e-6);
        assert!(band.q > 0.0 && band.q <= 18.0);
        assert!(band_poles_inside_unit_circle(band, 48_000));
    }
    let max = design
        .correction_db
        .iter()
        .copied()
        .fold(f64::NEG_INFINITY, f64::max);
    let min = design
        .correction_db
        .iter()
        .copied()
        .fold(f64::INFINITY, f64::min);
    assert!(max <= 6.0 + TOLERANCE_DB, "max correction {max}");
    assert!(min >= -12.0 - TOLERANCE_DB, "min correction {min}");
    assert!(design.preamp_db <= 0.0);
}

#[test]
fn narrow_null_is_not_filled() {
    let freqs = log_frequencies(20.0, 4_000.0, 400);
    let mut measured = vec![0.0; freqs.len()];
    let null = freqs
        .iter()
        .position(|hz| (*hz - 150.0).abs() < 2.0)
        .unwrap();
    measured[null] = -30.0;
    let target = vec![0.0; freqs.len()];
    let design = design_filter(&DesignRequest::new(&freqs, &measured, &target, 48_000)).unwrap();
    let index = design
        .correction_db
        .iter()
        .enumerate()
        .min_by(|a, b| {
            (freqs[a.0] - 150.0)
                .abs()
                .partial_cmp(&(freqs[b.0] - 150.0).abs())
                .unwrap()
        })
        .map(|(index, _)| index)
        .unwrap();
    assert!(
        design.correction_db[index] <= SKIRT_BOOST_DB + TOLERANCE_DB,
        "null got {} dB of boost",
        design.correction_db[index]
    );
}

#[test]
fn a_narrow_null_does_not_stop_the_boost_around_it() {
    // 5 dB short from 60 to 400 Hz, with a narrow null in the middle.
    let freqs = log_frequencies(20.0, 20_000.0, 480);
    let mut measured: Vec<f64> = freqs
        .iter()
        .map(|hz| {
            if (60.0..400.0).contains(hz) {
                -5.0
            } else {
                0.0
            }
        })
        .collect();
    let null = freqs.iter().position(|hz| *hz > 150.0).unwrap();
    for (offset, depth) in [(0, 6.0), (1, 12.0), (2, 6.0)] {
        measured[null - 1 + offset] -= depth;
    }
    let target = vec![0.0; freqs.len()];
    let design = design_filter(&DesignRequest::new(&freqs, &measured, &target, 48_000)).unwrap();
    assert!(
        design.correction_db[null] <= SKIRT_BOOST_DB + TOLERANCE_DB,
        "null got {} dB of boost",
        design.correction_db[null]
    );
    let around: Vec<f64> = freqs
        .iter()
        .zip(&design.correction_db)
        .filter(|(hz, _)| (75.0..120.0).contains(*hz) || (190.0..320.0).contains(*hz))
        .map(|(_, db)| *db)
        .collect();
    let mean = around.iter().sum::<f64>() / around.len() as f64;
    // With no allowance at all in the null this was 0 dB.
    assert!(mean > 1.0, "only {mean:.2} dB around the null");
}

#[test]
fn a_limited_range_is_not_boosted_above_its_end() {
    let freqs = log_frequencies(20.0, 20_000.0, 480);
    let target = vec![0.0; freqs.len()];
    let fine = log_frequencies(20.0, 20_000.0, 4_000);
    for end_hz in [200.0, 350.0, 1_000.0, 5_000.0] {
        // The room is 6 dB short from two octaves below the end upwards.
        let measured: Vec<f64> = freqs
            .iter()
            .map(|hz| if *hz > end_hz / 4.0 { -6.0 } else { 0.0 })
            .collect();
        let mut request = DesignRequest::new(&freqs, &measured, &target, 48_000);
        request.caps.max_frequency_hz = end_hz;
        let design = design_filter(&request).unwrap();
        let played = predicted_correction_db(&design.bands, 48_000, &fine).unwrap();
        let most = |above: bool| {
            fine.iter()
                .zip(&played)
                .filter(|(hz, _)| (**hz > end_hz) == above)
                .map(|(_, db)| *db)
                .fold(f64::MIN, f64::max)
        };
        // The bands are only checked at 24 frequencies per octave.
        assert!(
            most(true) <= SKIRT_BOOST_DB + 0.05,
            "{end_hz} Hz: {:.2} dB above the range",
            most(true)
        );
        assert!(
            most(false) > 2.0,
            "{end_hz} Hz: only {:.2} dB inside the range",
            most(false)
        );
    }
}

#[test]
fn a_limited_range_is_not_boosted_below_its_start() {
    let freqs = log_frequencies(20.0, 20_000.0, 480);
    let target = vec![0.0; freqs.len()];
    let fine = log_frequencies(20.0, 20_000.0, 4_000);
    for start_hz in [40.0, 80.0, 150.0, 300.0] {
        // The room is 6 dB short up to two octaves above the start.
        let measured: Vec<f64> = freqs
            .iter()
            .map(|hz| if *hz < start_hz * 4.0 { -6.0 } else { 0.0 })
            .collect();
        let mut request = DesignRequest::new(&freqs, &measured, &target, 48_000);
        request.caps.min_frequency_hz = start_hz;
        let design = design_filter(&request).unwrap();
        let played = predicted_correction_db(&design.bands, 48_000, &fine).unwrap();
        let most = |below: bool| {
            fine.iter()
                .zip(&played)
                .filter(|(hz, _)| (**hz < start_hz) == below)
                .map(|(_, db)| *db)
                .fold(f64::MIN, f64::max)
        };
        // The bands are only checked at 24 frequencies per octave.
        assert!(
            most(true) <= SKIRT_BOOST_DB + 0.05,
            "{start_hz} Hz: {:.2} dB below the range",
            most(true)
        );
        assert!(
            most(false) > 2.0,
            "{start_hz} Hz: only {:.2} dB inside the range",
            most(false)
        );
    }
}

#[test]
fn caps_limit_large_cuts_and_boosts() {
    let freqs = log_frequencies(20.0, 20_000.0, 400);
    let mut measured = vec![0.0; freqs.len()];
    let peak = freqs
        .iter()
        .position(|hz| (*hz - 100.0).abs() < 1.0)
        .unwrap();
    measured[peak] = 25.0;
    let target = vec![0.0; freqs.len()];
    let design = design_filter(&DesignRequest::new(&freqs, &measured, &target, 48_000)).unwrap();
    assert!(design
        .correction_db
        .iter()
        .all(|value| *value >= -12.0 - TOLERANCE_DB && *value <= 6.0 + TOLERANCE_DB));
    assert!(design.bands.iter().all(|band| band.gain_db >= -12.0 - 1e-6));
}

#[test]
fn the_limits_hold_between_the_design_points() {
    let room = living_room();
    let excess = room.excess(&room.design().bands, 20.1);
    assert!(excess <= TOLERANCE_DB, "living room: {excess:.2} dB over");
    for seed in 0..30 {
        let room = seeded_room(seed);
        let excess = room.excess(&room.design().bands, 20.1);
        assert!(excess <= TOLERANCE_DB, "room {seed}: {excess:.2} dB over");
    }
}

#[test]
fn a_placed_band_has_the_response_of_its_filter() {
    let freqs = log_frequencies(5.0, 23_900.0, 500);
    for candidate in build_candidates(&freqs, 480, 48_000, 18.0).unwrap() {
        for gain_db in [-12.0, 1.0, 6.0] {
            let placed = PlacedBand::new(&candidate, gain_db, 48_000, &freqs).response;
            let band = RoomBand {
                frequency_hz: candidate.frequency_hz,
                gain_db,
                q: candidate.q,
            };
            let filter = predicted_correction_db(&[band], 48_000, &freqs).unwrap();
            for ((hz, placed), filter) in freqs.iter().zip(placed).zip(filter) {
                assert!((placed - filter).abs() < 1e-3, "{band:?} at {hz} Hz");
            }
        }
    }
}

#[test]
fn predicted_curve_matches_band_sum() {
    let freqs = log_frequencies(20.0, 20_000.0, 120);
    let bands = [
        RoomBand {
            frequency_hz: 100.0,
            gain_db: -4.0,
            q: 4.0,
        },
        RoomBand {
            frequency_hz: 1_000.0,
            gain_db: 2.0,
            q: 1.0,
        },
    ];
    let direct = predicted_correction_db(&bands, 48_000, &freqs).unwrap();
    let manual: Vec<f64> = bands
        .iter()
        .flat_map(|band| {
            let coeffs = BiquadCoeffs::new(
                FilterKind::Peaking,
                48_000.0,
                band.frequency_hz as f32,
                band.gain_db as f32,
                band.q as f32,
            );
            freqs
                .iter()
                .map(move |hz| f64::from(coeffs.response_db(*hz as f32, 48_000.0)))
        })
        .collect();
    let manual: Vec<f64> = freqs
        .iter()
        .enumerate()
        .map(|(index, _)| manual[index] + manual[index + freqs.len()])
        .collect();
    for (a, b) in direct.iter().zip(manual.iter()) {
        assert!((a - b).abs() < 1e-9);
    }
}

#[test]
fn invalid_requests_return_errors() {
    let freqs = log_frequencies(20.0, 20_000.0, 100);
    let values = vec![0.0; 100];
    let request = DesignRequest::new(&freqs, &values[..99], &values, 48_000);
    assert!(design_filter(&request).is_err());
    let request = DesignRequest::new(&freqs, &values, &values, 0);
    assert!(design_filter(&request).is_err());
    let empty: [f64; 0] = [];
    let request = DesignRequest::new(&empty, &empty, &empty, 48_000);
    assert!(design_filter(&request).is_err());
    let mut bad_freqs = freqs.clone();
    bad_freqs.swap(0, 1);
    let request = DesignRequest::new(&bad_freqs, &values, &values, 48_000);
    assert!(design_filter(&request).is_err());
    let mut bad_values = values.clone();
    bad_values[0] = f64::NAN;
    let request = DesignRequest::new(&freqs, &bad_values, &values, 48_000);
    assert!(design_filter(&request).is_err());
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(32))]

    #[test]
    fn peaking_bands_are_always_stable(
        frequency in 20.0f64..20_000.0,
        gain in -12.0f64..6.0,
        q in 0.1f64..18.0,
        rate in prop::sample::select(vec![44_100u32, 48_000, 96_000]),
    ) {
        let band = RoomBand { frequency_hz: frequency.min(rate as f64 * 0.45), gain_db: gain, q };
        prop_assert!(band_poles_inside_unit_circle(&band, rate));
    }

    #[test]
    fn design_never_panics_on_random_curves(
        values in prop::collection::vec(-40.0f64..40.0, 48..64),
    ) {
        let freqs = log_frequencies(20.0, 20_000.0, values.len());
        let target: Vec<f64> = vec![0.0; values.len()];
        let request = DesignRequest::new(&freqs, &values, &target, 48_000);
        let _ = design_filter(&request);
    }
}
