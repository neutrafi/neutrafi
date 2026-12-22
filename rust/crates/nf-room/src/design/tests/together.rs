use super::rooms::Seeded;
use super::*;
use crate::design::filter::Task;
use crate::design::together::{best_gains, gain_range};

#[test]
fn a_cut_beside_the_range_makes_room_for_the_boost_inside() {
    // The room is 6 dB short from the start of the range to two octaves above.
    let freqs = log_frequencies(20.0, 20_000.0, 480);
    let measured: Vec<f64> = freqs
        .iter()
        .map(|hz| if *hz < 320.0 { -6.0 } else { 0.0 })
        .collect();
    let target = vec![0.0; freqs.len()];
    let mut request = DesignRequest::new(&freqs, &measured, &target, 48_000);
    request.caps.min_frequency_hz = 80.0;
    let design = design_filter(&request).unwrap();
    let first_octave = log_frequencies(80.0, 160.0, 100);
    let boost = predicted_correction_db(&design.bands, 48_000, &first_octave).unwrap();
    let mean = boost.iter().sum::<f64>() / boost.len() as f64;
    // With the gains fitted one at a time this was 0.8 dB.
    assert!(mean > 4.0, "only {mean:.2} dB in the first octave");
}

#[test]
fn no_other_gains_inside_the_limits_are_better() {
    let watched = log_frequencies(20.0, 20_000.0, 192);
    let candidates = build_candidates(&watched, watched.len(), 48_000, 18.0).unwrap();
    let mut random = Seeded(1);
    let mut held_back = 0;
    for _ in 0..20 {
        let task = |max_boost_db: f64| Task {
            goal: watched
                .iter()
                .map(|hz| (hz / 300.0).ln().sin() * 6.0)
                .collect(),
            watched: watched.clone(),
            max_boost_db: vec![max_boost_db; watched.len()],
            candidates: Vec::new(),
            caps: FilterCaps {
                max_cut_db: 4.0,
                ..FilterCaps::default()
            },
            sample_rate: 48_000,
        };
        let chosen: Vec<&Candidate> = (0..5)
            .map(|_| &candidates[random.between(0.0, candidates.len() as f64) as usize])
            .collect();
        let units: Vec<&[f64]> = chosen.iter().map(|band| &band.response[..]).collect();
        let (free, limited) = (task(24.0), task(2.0));
        let sum = |gains: &[f64]| -> Vec<f64> {
            (0..watched.len())
                .map(|point| {
                    gains
                        .iter()
                        .zip(&units)
                        .map(|(gain, unit)| gain * unit[point])
                        .sum()
                })
                .collect()
        };
        let cost = |gains: &[f64]| {
            let off = residual(&limited.goal, &sum(gains));
            let price: f64 = gains
                .iter()
                .zip(&chosen)
                .map(|(gain, band)| 0.05 * band.energy * gain * gain)
                .sum();
            dot(&off, &off) + price
        };
        let inside = |gains: &[f64], by: f64| {
            let within = |value: f64, (low, high)| (low - by..=high + by).contains(&value);
            sum(gains).iter().all(|db| within(*db, (-4.0, 2.0)))
                && (gains.iter().zip(&chosen))
                    .all(|(gain, band)| within(*gain, gain_range(&limited, band)))
        };
        let best = best_gains(&limited, &chosen, &units).unwrap().gains;
        assert!(inside(&best, 2e-4), "{best:?} breaks a limit");
        let without = best_gains(&free, &chosen, &units).unwrap().gains;
        held_back += usize::from(!inside(&without, 0.1));
        for step in [0.01, 0.3] {
            for _ in 0..500 {
                let other: Vec<f64> = best
                    .iter()
                    .map(|gain| gain + random.between(-step, step))
                    .collect();
                assert!(
                    !inside(&other, 0.0) || cost(&other) > cost(&best) - 0.01,
                    "{other:?} is better than {best:?}"
                );
            }
        }
    }
    assert!(held_back > 5, "the limits only mattered {held_back} times");
}
