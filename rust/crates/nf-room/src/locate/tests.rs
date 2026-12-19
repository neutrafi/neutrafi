use super::*;
use crate::image_source::add_white_noise;
use crate::image_source::NoiseSpec;
use crate::image_source::SPEED_OF_SOUND_M_S;
use crate::scenario::{Scenario, Speaker};

#[test]
fn clicks_have_the_planned_length_and_level() {
    let a = click(ClickBand::A, 48_000);
    assert_eq!(a.in_phase.len(), 1_440);
    assert_eq!(click(ClickBand::B, 48_000).in_phase.len(), 960);
    assert_eq!(click(ClickBand::C, 48_000).in_phase.len(), 1_920);
    assert!(a.in_phase.iter().all(|x| x.abs() <= 0.5));
    assert!(a.in_phase[0].abs() < 1e-9);
    assert!(a.in_phase[a.in_phase.len() - 1].abs() < 1e-9);
}

#[test]
fn finds_a_clean_click_at_its_sample() {
    let click = click(ClickBand::A, 48_000);
    let mut recording = vec![0.0; 10_000];
    for (n, x) in click.in_phase.iter().enumerate() {
        recording[3_000 + n] += *x;
    }
    let arrival = detect_arrival(&recording, &click, 0..10_000).expect("arrival");
    assert!(
        (arrival.sample - 3_000.0).abs() < 0.05,
        "{}",
        arrival.sample
    );
}

#[test]
fn the_search_window_selects_the_click() {
    let click = click(ClickBand::B, 48_000);
    let mut recording = vec![0.0; 12_000];
    for start in [2_000, 8_000] {
        for (n, x) in click.in_phase.iter().enumerate() {
            recording[start + n] += *x;
        }
    }
    let arrival = detect_arrival(&recording, &click, 5_000..12_000).expect("arrival");
    assert!(
        (arrival.sample - 8_000.0).abs() < 0.05,
        "{}",
        arrival.sample
    );
}

#[test]
fn silence_has_no_arrival() {
    let click = click(ClickBand::A, 48_000);
    assert!(detect_arrival(&vec![0.0; 6_000], &click, 0..6_000).is_none());
    assert!(detect_arrival(&[0.0; 100], &click, 0..100).is_none());
}

#[test]
fn room_arrivals_are_within_five_centimetres() {
    let scenario = Scenario::living_room();
    let fs = scenario.sample_rate;
    let offset = 4_800usize;
    let mut errors_m = Vec::new();
    for band in [ClickBand::A, ClickBand::B] {
        let click = click(band, fs);
        let mut excitation = vec![0.0; offset];
        excitation.extend_from_slice(&click.in_phase);
        excitation.extend(vec![0.0; 4_800]);
        for (index, mic) in scenario.seat_cluster().into_iter().enumerate() {
            for speaker in [Speaker::Left, Speaker::Right] {
                let noise = NoiseSpec::new(30.0, 11 + index as u64).expect("noise");
                let recording = scenario
                    .record(speaker, mic, &excitation, Some(noise), 0.0)
                    .expect("record");
                let source = scenario.speaker(speaker);
                let distance = ((source.x - mic.x).powi(2)
                    + (source.y - mic.y).powi(2)
                    + (source.z - mic.z).powi(2))
                .sqrt();
                let truth = offset as f64 + distance / SPEED_OF_SOUND_M_S * f64::from(fs);
                let arrival =
                    detect_arrival(&recording, &click, offset..offset + 2_400).expect("arrival");
                errors_m.push(samples_to_metres((arrival.sample - truth).abs(), fs));
            }
        }
    }
    errors_m.sort_by(f64::total_cmp);
    let median = errors_m[errors_m.len() / 2];
    let worst = errors_m[errors_m.len() - 1];
    println!("arrival error median {median:.4} m, worst {worst:.4} m");
    assert!(median <= 0.02, "median {median}");
    assert!(worst <= 0.05, "worst {worst}");
}

fn living_geometry(listener_side: [f64; 2]) -> PairGeometry {
    let scenario = Scenario::living_room();
    PairGeometry {
        left: [scenario.left.x, scenario.left.y],
        right: [scenario.right.x, scenario.right.y],
        speaker_height_m: scenario.left.z,
        ear_height_m: scenario.seat.z,
        listener_side,
    }
}

fn distance(a: crate::image_source::Vec3, b: crate::image_source::Vec3) -> f64 {
    ((a.x - b.x).powi(2) + (a.y - b.y).powi(2) + (a.z - b.z).powi(2)).sqrt()
}

/// Deterministic uniform noise in ±amplitude.
fn noise_source(mut seed: u64) -> impl FnMut(f64) -> f64 {
    move |amplitude| {
        seed = seed
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        ((seed >> 11) as f64 / (1u64 << 53) as f64 - 0.5) * 2.0 * amplitude
    }
}

#[test]
fn exact_ranges_solve_to_the_seat_cluster() {
    let scenario = Scenario::living_room();
    let geometry = living_geometry([2.5, 3.0]);
    for mic in scenario.seat_cluster() {
        let left = distance(scenario.left, mic);
        let right = distance(scenario.right, mic);
        let fix = solve_two_ranges(&geometry, left, right).expect("fix");
        let error = (fix.x - mic.x).hypot(fix.y - mic.y);
        // Spots 10 cm above or below ear height cost a few millimetres.
        assert!(error < 0.01, "error {error} at {mic:?}");
        assert_eq!(fix.residual_m, 0.0);
    }
}

#[test]
fn the_listener_side_picks_the_mirror_point() {
    let scenario = Scenario::living_room();
    let left = distance(scenario.left, scenario.seat);
    let right = distance(scenario.right, scenario.seat);
    let fix = solve_two_ranges(&living_geometry([2.5, 0.0]), left, right).expect("fix");
    assert!((fix.x - 2.5).abs() < 1e-9, "{}", fix.x);
    assert!((fix.y - (2.0 * 0.7 - 3.1)).abs() < 1e-9, "{}", fix.y);
}

#[test]
fn small_range_mismatches_land_on_the_speaker_line() {
    let mut geometry = living_geometry([2.5, 3.0]);
    geometry.ear_height_m = geometry.speaker_height_m;
    let touching = solve_two_ranges(&geometry, 1.0, 1.0).expect("touching");
    assert!((touching.x - 2.5).abs() < 1e-9 && (touching.y - 0.7).abs() < 1e-9);
    let short = solve_two_ranges(&geometry, 0.9, 0.9).expect("short");
    assert!(
        (short.residual_m - 0.2).abs() < 1e-9,
        "{}",
        short.residual_m
    );
    assert!((short.y - 0.7).abs() < 1e-9);
    assert!(solve_two_ranges(&geometry, 0.8, 0.8).is_none());
}

#[test]
fn bad_ranges_have_no_fix() {
    let geometry = living_geometry([2.5, 3.0]);
    assert!(solve_two_ranges(&geometry, f64::NAN, 2.0).is_none());
    assert!(solve_two_ranges(&geometry, -1.0, 2.0).is_none());
    let mut same = geometry;
    same.right = same.left;
    assert!(solve_two_ranges(&same, 2.0, 2.0).is_none());
}

fn fix_at(x: f64, y: f64) -> Option<Fix> {
    Some(Fix {
        x,
        y,
        residual_m: 0.0,
    })
}

#[test]
fn the_tracker_settles_on_a_still_mic() {
    let mut noise = noise_source(12_345);
    let mut tracker = Tracker::new(TrackerConfig::default());
    assert!(tracker.update(0.15, None).is_none());
    let mut state = None;
    for _ in 0..40 {
        state = tracker.update(0.15, fix_at(2.5 + noise(0.03), 3.1 + noise(0.03)));
    }
    let state = state.expect("state");
    let error = (state.x_m - 2.5).hypot(state.y_m - 3.1);
    assert!(error < 0.025, "error {error}");
    assert!(state.uncertainty_m < 0.05, "{}", state.uncertainty_m);
    assert_eq!(state.tracking, TrackingState::Ok);
}

#[test]
fn the_tracker_follows_a_walking_mic() {
    let mut noise = noise_source(777);
    let mut tracker = Tracker::new(TrackerConfig::default());
    let mut worst = 0.0_f64;
    for step in 0..60 {
        let t = f64::from(step) * 0.15;
        let (x, y) = (1.0 + 0.3 * t, 3.0);
        let state = tracker
            .update(0.15, fix_at(x + noise(0.02), y + noise(0.02)))
            .expect("state");
        if t >= 2.0 {
            worst = worst.max((state.x_m - x).hypot(state.y_m - y));
            assert_eq!(state.tracking, TrackingState::Ok);
        }
    }
    assert!(worst < 0.05, "worst {worst}");
}

#[test]
fn the_tracker_ignores_outliers_then_searches_and_loses() {
    let mut noise = noise_source(99);
    let mut tracker = Tracker::new(TrackerConfig::default());
    for _ in 0..30 {
        tracker.update(0.15, fix_at(2.5 + noise(0.02), 3.1 + noise(0.02)));
    }
    let outlier = tracker.update(0.15, fix_at(3.5, 3.1)).expect("state");
    assert!((outlier.x_m - 2.5).abs() < 0.05, "{}", outlier.x_m);
    assert_eq!(outlier.tracking, TrackingState::Ok);
    let mut state = outlier;
    for _ in 0..3 {
        state = tracker.update(0.15, None).expect("state");
    }
    assert_eq!(state.tracking, TrackingState::Searching);
    for _ in 0..7 {
        state = tracker.update(0.15, None).expect("state");
    }
    assert_eq!(state.tracking, TrackingState::Lost);
    let restarted = tracker.update(0.15, fix_at(1.0, 1.0)).expect("state");
    assert_eq!((restarted.x_m, restarted.y_m), (1.0, 1.0));
    assert_eq!(restarted.tracking, TrackingState::Ok);
}

#[test]
fn drift_pools_groups_with_their_own_offsets() {
    let mut drift = DriftEstimator::new();
    assert!(drift.clock_ratio().is_none());
    let ratio = 1.0 - 20e-6;
    for k in 0..5 {
        let t = 1.0e6 + f64::from(k) * 14_400.0;
        drift.add(0, t, t * ratio + 500.0);
        drift.add(7, t + 3.0e7, (t + 3.0e7) * ratio + 9_000.0);
    }
    assert!((drift.drift_ppm().expect("ppm") + 20.0).abs() < 1e-6);
    drift.add(9, 5.0, 5.0);
    drift.add(1, f64::NAN, 1.0);
    assert!((drift.drift_ppm().expect("ppm") + 20.0).abs() < 1e-6);
}

#[test]
fn ranges_undo_latency_and_drift() {
    let fs = 48_000;
    let ratio = 1.0 + 50e-6;
    let latency = 1_000.0;
    let scheduled = 10.0 * 48_000.0;
    let travel = 2.5 / SPEED_OF_SOUND_M_S * 48_000.0;
    let arrival = (scheduled + latency + travel) * ratio;
    assert!((click_range_m(scheduled, arrival, ratio, latency, fs) - 2.5).abs() < 1e-9);
    let grille_travel = 0.02 / SPEED_OF_SOUND_M_S * 48_000.0;
    let grille = [
        (0.0, (latency + grille_travel) * ratio),
        (14_400.0, (14_400.0 + latency + grille_travel) * ratio),
    ];
    let found = grille_latency_samples(&grille, ratio, 0.02, fs).expect("latency");
    assert!((found - latency).abs() < 1e-6, "{found}");
    assert!(grille_latency_samples(&[], ratio, 0.02, fs).is_none());
}

#[test]
fn grille_then_seat_locates_within_plan_bounds() {
    let scenario = Scenario::living_room();
    let fs = scenario.sample_rate;
    let fs_f = f64::from(fs);
    let click = click(ClickBand::A, fs);
    let offset = 4_800usize;
    let ratio_true = 1.0 + 50e-6;
    let latency_true = |speaker: Speaker| match speaker {
        Speaker::Left => 1_234.5,
        Speaker::Right => 1_246.25,
    };
    let render = |speaker: Speaker, mic: crate::image_source::Vec3| {
        let mut excitation = vec![0.0; offset];
        excitation.extend_from_slice(&click.in_phase);
        excitation.extend(vec![0.0; 4_800]);
        scenario
            .record(speaker, mic, &excitation, None, 0.0)
            .expect("record")
    };
    let mut seed = 1_000u64;
    let mut arrival = |clean: &[f64], speaker: Speaker, scheduled: f64| {
        seed += 1;
        let noisy = add_white_noise(clean, 30.0, seed).expect("noise");
        let found = detect_arrival(&noisy, &click, offset..offset + 2_400).expect("arrival");
        (scheduled + latency_true(speaker) + found.sample - offset as f64) * ratio_true
    };

    // Grille step: the mic 2 cm in front of each speaker for 3 s.
    let grille_m = 0.02;
    let mut drift = DriftEstimator::new();
    let mut grille_clicks = [Vec::new(), Vec::new()];
    for (group, speaker) in [Speaker::Left, Speaker::Right].into_iter().enumerate() {
        let source = scenario.speaker(speaker);
        let mic = crate::image_source::Vec3::new(source.x, source.y + grille_m, source.z);
        let clean = render(speaker, mic);
        for k in 0..10 {
            let scheduled = (group as f64 * 3.5 + f64::from(k) * 0.3) * fs_f;
            let observed = arrival(&clean, speaker, scheduled);
            drift.add(group as u32, scheduled, observed);
            grille_clicks[group].push((scheduled, observed));
        }
    }
    let ratio = drift.clock_ratio().expect("ratio");
    let drift_ppm = drift.drift_ppm().expect("ppm");
    assert!((drift_ppm - 50.0).abs() < 1.0, "drift {drift_ppm}");
    let latency = [
        grille_latency_samples(&grille_clicks[0], ratio, grille_m, fs).expect("left"),
        grille_latency_samples(&grille_clicks[1], ratio, grille_m, fs).expect("right"),
    ];

    // A minute later at the seat, where uncorrected drift would cost a metre.
    let geometry = PairGeometry {
        left: [scenario.left.x, scenario.left.y],
        right: [scenario.right.x, scenario.right.y],
        speaker_height_m: scenario.left.z,
        ear_height_m: scenario.seat.z,
        listener_side: [scenario.seat.x, scenario.seat.y],
    };
    let mut errors_m = Vec::new();
    for (spot, mic) in scenario.seat_cluster().into_iter().enumerate() {
        let clean = [render(Speaker::Left, mic), render(Speaker::Right, mic)];
        for k in 0..4 {
            let left_at = (60.0 + spot as f64 * 2.0 + f64::from(k) * 0.3) * fs_f;
            let right_at = left_at + 0.15 * fs_f;
            let left_observed = arrival(&clean[0], Speaker::Left, left_at);
            let right_observed = arrival(&clean[1], Speaker::Right, right_at);
            let left_m = click_range_m(left_at, left_observed, ratio, latency[0], fs);
            let right_m = click_range_m(right_at, right_observed, ratio, latency[1], fs);
            let fix = solve_two_ranges(&geometry, left_m, right_m).expect("fix");
            errors_m.push((fix.x - mic.x).hypot(fix.y - mic.y));
        }
    }
    errors_m.sort_by(f64::total_cmp);
    let median = errors_m[errors_m.len() / 2];
    let p95 = errors_m[(errors_m.len() * 95).div_ceil(100) - 1];
    println!("seat fixes: median {median:.4} m, p95 {p95:.4} m");
    assert!(median <= 0.05, "median {median}");
    assert!(p95 <= 0.10, "p95 {p95}");
}

/// Deterministic jitter in −2..=+2 mm.
fn jitter_m(i: usize) -> f64 {
    ((i * 7) % 5) as f64 * 0.001 - 0.002
}

/// Alternating clicks, 8 per second in all, from `start_s` for `seconds`.
fn feed(
    detector: &mut StillnessDetector,
    start_s: f64,
    seconds: f64,
    range: impl Fn(f64, usize) -> f64,
) {
    let count = (seconds * 8.0).round() as usize;
    for i in 0..count {
        let time = start_s + i as f64 / 8.0;
        let speaker = i % 2;
        detector.add(time, speaker, range(time, speaker) + jitter_m(i));
    }
}

fn steady(_: f64, speaker: usize) -> f64 {
    if speaker == 0 {
        2.0
    } else {
        2.3
    }
}

#[test]
fn a_still_mic_with_millimetre_jitter_is_still() {
    let mut detector = StillnessDetector::new(StillnessConfig::default());
    feed(&mut detector, 0.0, 1.25, steady);
    assert!(detector.is_still());
}

#[test]
fn a_slowly_moving_mic_is_not_still() {
    let mut detector = StillnessDetector::new(StillnessConfig::default());
    // 3 cm/s towards speaker 0 and away from speaker 1.
    feed(&mut detector, 0.0, 1.5, |time, speaker| {
        if speaker == 0 {
            2.0 - 0.03 * time
        } else {
            2.3 + 0.03 * time
        }
    });
    assert!(!detector.is_still());
}

#[test]
fn stillness_needs_a_full_window() {
    let mut detector = StillnessDetector::new(StillnessConfig::default());
    feed(&mut detector, 0.0, 0.5, steady);
    assert!(!detector.is_still());
    feed(&mut detector, 0.5, 0.75, steady);
    assert!(detector.is_still());
}

#[test]
fn one_speaker_is_enough() {
    let mut detector = StillnessDetector::new(StillnessConfig::default());
    for i in 0..6 {
        detector.add(i as f64 * 0.25, 0, 1.8 + jitter_m(i));
    }
    assert!(detector.is_still());
}

#[test]
fn a_jump_breaks_stillness_until_a_window_passes() {
    let mut detector = StillnessDetector::new(StillnessConfig::default());
    feed(&mut detector, 0.0, 1.25, steady);
    assert!(detector.is_still());
    detector.add(1.25, 0, 2.03);
    assert!(!detector.is_still());
    feed(&mut detector, 1.375, 1.25, |_, speaker| {
        if speaker == 0 {
            2.03
        } else {
            2.27
        }
    });
    assert!(detector.is_still());
}

#[test]
fn bad_input_is_ignored_and_reset_clears() {
    let mut detector = StillnessDetector::new(StillnessConfig::default());
    feed(&mut detector, 0.0, 1.25, steady);
    detector.add(f64::NAN, 0, 2.0);
    detector.add(1.3, 0, f64::INFINITY);
    detector.add(0.2, 0, 5.0);
    assert!(detector.is_still());
    detector.reset();
    assert!(!detector.is_still());
}
