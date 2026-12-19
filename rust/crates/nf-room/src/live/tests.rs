use super::*;
use crate::image_source::{add_white_noise, Vec3};
use crate::locate::{click, detect_arrival, ClickBand, Fix, PairGeometry};
use crate::scenario::{apply_clock_drift, Scenario, Speaker};

const FS: u32 = 48_000;
const GRILLE_M: f64 = 0.02;
const DRIFT_PPM: f64 = 50.0;
const LOST: usize = 7_777;

/// Six seconds of clicks: the mic at the left grille for ten periods, then
/// at the right grille. 50 ppm drift, 30 dB noise, and the first 7 777
/// samples lost so the stream starts at an unknown time. Returns the
/// stream and the capture index where the second hold starts.
fn grille_stream(swap: bool) -> (Vec<f64>, usize) {
    let scenario = Scenario::living_room();
    let schedule = ClickSchedule::new(FS);
    let [left, right] = schedule.render(&click(ClickBand::B, FS), 20);
    let (to_left, to_right) = if swap {
        (&right, &left)
    } else {
        (&left, &right)
    };
    let at_grille = |speaker: Speaker| {
        let source = scenario.speaker(speaker);
        Vec3::new(source.x, source.y + GRILLE_M, source.z)
    };
    let heard_at = |mic: Vec3| -> Vec<f64> {
        let a = scenario
            .record(Speaker::Left, mic, to_left, None, 0.0)
            .expect("left");
        let b = scenario
            .record(Speaker::Right, mic, to_right, None, 0.0)
            .expect("right");
        a.iter().zip(&b).map(|(x, y)| x + y).collect()
    };
    let near_left = heard_at(at_grille(Speaker::Left));
    let near_right = heard_at(at_grille(Speaker::Right));
    let split = 10 * schedule.period_samples as usize;
    let mut mix = near_left[..split].to_vec();
    mix.extend_from_slice(&near_right[split..]);
    let drifted = apply_clock_drift(&mix, DRIFT_PPM);
    let noisy = add_white_noise(&drifted, 30.0, 11).expect("noise");
    let lost = 7_777;
    let second_hold = (split as f64 * (1.0 + DRIFT_PPM * 1e-6)) as usize - lost;
    (noisy[lost..].to_vec(), second_hold)
}

fn grille_from(stream: &[f64], split: usize) -> (Option<GrilleResult>, Option<f64>) {
    let click = click(ClickBand::B, FS);
    let schedule = ClickSchedule::new(FS);
    let first = loudest_arrivals(&stream[..split], &click, &schedule);
    let second: Vec<f64> = loudest_arrivals(&stream[split..], &click, &schedule)
        .into_iter()
        .map(|arrival| arrival + split as f64)
        .collect();
    let grille = grille_result(&first, &second, &schedule, GRILLE_M, FS);
    let spacing = grille.and_then(|grille| {
        grille_spacing_m(
            &stream[split..],
            split as f64,
            &click,
            &schedule,
            &grille,
            GRILLE_M,
            FS,
        )
    });
    (grille, spacing)
}

#[test]
fn the_schedule_spaces_right_clicks_unevenly() {
    let schedule = ClickSchedule::new(FS);
    assert_eq!(schedule.period_samples, 14_400.0);
    assert_eq!(schedule.scheduled(0, 1), 5_760.0);
    assert_eq!(schedule.scheduled(2, 0), 28_800.0);
    let click = click(ClickBand::A, FS);
    let [left, right] = schedule.render(&click, 3);
    let len = click.in_phase.len();
    assert_eq!(left.len(), 3 * 14_400 + len);
    assert_eq!(&left[14_400..14_400 + len], click.in_phase.as_slice());
    assert_eq!(&right[5_760..5_760 + len], click.in_phase.as_slice());
    assert!(left[5_760..5_760 + len].iter().all(|sample| *sample == 0.0));
}

#[test]
fn the_grille_finds_drift_wiring_and_spacing() {
    let (stream, split) = grille_stream(false);
    let (grille, spacing) = grille_from(&stream, split);
    let grille = grille.expect("grille");
    let spacing = spacing.expect("spacing");
    let ppm = (grille.clock_ratio - 1.0) * 1e6;
    println!(
        "normal wiring: {ppm:.2} ppm, latency {:?}, spacing {spacing:.4} m",
        grille.latency_samples
    );
    assert!(!grille.swapped);
    assert!((ppm - DRIFT_PPM).abs() < 3.0, "drift {ppm}");
    assert!((spacing - 2.0).abs() <= 0.02, "spacing {spacing}");
}

#[test]
fn swapped_cables_are_found() {
    let (stream, split) = grille_stream(true);
    let (grille, spacing) = grille_from(&stream, split);
    let grille = grille.expect("grille");
    let spacing = spacing.expect("spacing");
    println!(
        "swapped wiring: latency {:?}, spacing {spacing:.4} m",
        grille.latency_samples
    );
    assert!(grille.swapped);
    assert!((spacing - 2.0).abs() <= 0.02, "spacing {spacing}");
}

#[test]
fn onset_ignores_a_close_reflection() {
    let click = click(ClickBand::B, FS);
    let len = click.in_phase.len();
    let mut recording = vec![0.0; 4 * len];
    for (n, sample) in click.in_phase.iter().enumerate() {
        recording[1_000 + n] += sample;
        recording[1_063 + n] += 0.7 * sample;
    }
    let (onset, _) = click_onset(&recording, &click, 0..2 * len).expect("onset");
    let peak = detect_arrival(&recording, &click, 0..2 * len).expect("peak");
    println!("onset {onset:.3}, peak {:.3}", peak.sample);
    assert!((onset - 1_000.0).abs() < 0.5, "onset {onset}");
    assert!(click_onset(&recording[1_010..], &click, 0..len).is_none());
}

#[test]
fn unsteady_or_short_holds_give_nothing() {
    let schedule = ClickSchedule::new(FS);
    let steady: Vec<f64> = (0..6).map(|k| 1_000.0 + f64::from(k) * 14_400.0).collect();
    let right: Vec<f64> = steady.iter().map(|a| a + 5_760.0).collect();
    assert!(grille_result(&steady, &right, &schedule, GRILLE_M, FS).is_some());
    assert!(grille_result(&steady[..2], &right, &schedule, GRILLE_M, FS).is_none());
    // Half a period apart fits neither wiring.
    let halfway: Vec<f64> = steady.iter().map(|a| a + 7_200.0).collect();
    assert!(grille_result(&steady, &halfway, &schedule, GRILLE_M, FS).is_none());
    assert!(grille_result(&steady, &right, &schedule, f64::NAN, FS).is_none());
}

/// Clicks heard along a path: the mic held at each spot for whole periods,
/// with 50 ppm drift, 30 dB noise and the first `LOST` samples lost.
fn stream_along(segments: &[(Vec3, u64)]) -> Vec<f64> {
    let schedule = ClickSchedule::new(FS);
    let periods: u64 = segments.iter().map(|(_, count)| count).sum();
    let channels = schedule.render(&click(ClickBand::B, FS), periods);
    let period = schedule.period_samples as usize;
    let spots: Vec<(Vec3, usize)> = segments
        .iter()
        .map(|(mic, count)| (*mic, *count as usize * period))
        .collect();
    record_along(&channels, &spots)
}

/// `channels` heard with the mic at each spot for its number of playback
/// samples, the last spot to the end; then drift, noise and loss as in
/// [`stream_along`].
fn record_along(channels: &[Vec<f64>; 2], segments: &[(Vec3, usize)]) -> Vec<f64> {
    let scenario = Scenario::living_room();
    let mut mix = vec![0.0; channels[0].len() + FS as usize];
    let mut start = 0;
    for (index, (mic, count)) in segments.iter().enumerate() {
        let end = if index + 1 == segments.len() {
            channels[0].len()
        } else {
            start + count
        };
        for (speaker, channel) in [
            (Speaker::Left, &channels[0]),
            (Speaker::Right, &channels[1]),
        ] {
            let heard = scenario
                .record(speaker, *mic, &channel[start..end], None, 0.0)
                .expect("record");
            for (n, sample) in heard.iter().enumerate() {
                if let Some(slot) = mix.get_mut(start + n) {
                    *slot += sample;
                }
            }
        }
        start = end;
    }
    let drifted = apply_clock_drift(&mix, DRIFT_PPM);
    let noisy = add_white_noise(&drifted, 30.0, 23).expect("noise");
    noisy[LOST..].to_vec()
}

/// Fixes before a five-second pause in the clicks, fixes after it and the
/// `Resumed` distance. The mic is at the seat until halfway through the
/// pause, then at `after`; the clicks restart at another phase.
fn across_a_pause(after: Vec3) -> (Vec<Fix>, Vec<Fix>, Option<f64>) {
    let scenario = Scenario::living_room();
    let schedule = ClickSchedule::new(FS);
    let period = schedule.period_samples as usize;
    let ratio = 1.0 + DRIFT_PPM * 1e-6;
    let capture = |playback: usize| (playback as f64 * ratio) as usize - LOST;
    let click = click(ClickBand::B, FS);
    let (before, gap) = (33, 5 * FS as usize + 3_137);
    let restart = before * period + gap;
    let first = schedule.render(&click, before as u64);
    let second = schedule.render(&click, 12);
    let channels = [0, 1].map(|channel| {
        let mut samples = first[channel][..before * period].to_vec();
        samples.resize(restart, 0.0);
        samples.extend_from_slice(&second[channel]);
        samples
    });
    let at_grille = |speaker: Speaker| {
        let source = scenario.speaker(speaker);
        Vec3::new(source.x, source.y + GRILLE_M, source.z)
    };
    let stream = record_along(
        &channels,
        &[
            (at_grille(Speaker::Left), 11 * period),
            (at_grille(Speaker::Right), 12 * period),
            (scenario.seat, 10 * period + gap / 2),
            (after, 0),
        ],
    );

    let left = scenario.speaker(Speaker::Left);
    let mut tracking = LiveTracking::new(FS, GRILLE_M, left.z, scenario.seat.z);
    let (pause_at, resume_at) = (
        capture(before * period + FS as usize / 10),
        capture(restart - FS as usize / 4),
    );
    let (mut held, mut paused, mut resumed) = (false, false, false);
    let (mut fixes_before, mut fixes_after, mut moved) = (Vec::new(), Vec::new(), None);
    let mut start = 0;
    while start < stream.len() {
        let end = (start + 960).min(stream.len());
        if start == 960 {
            tracking.start_hold(0);
        }
        if start >= capture(11 * period) && !held {
            tracking.start_hold(1);
            held = true;
        }
        if start >= pause_at && !paused {
            tracking.pause();
            paused = true;
        }
        let mut events = Vec::new();
        if start >= resume_at && !resumed {
            events.extend(tracking.resume(start as u64));
            resumed = true;
        }
        events.extend(tracking.push(start as u64, &stream[start..end]));
        for event in events {
            match event {
                TrackingEvent::Update(LiveUpdate { fix: Some(fix), .. }) if paused => {
                    assert!(resumed, "no updates while paused");
                    fixes_after.push(fix);
                }
                TrackingEvent::Update(LiveUpdate { fix: Some(fix), .. }) => fixes_before.push(fix),
                TrackingEvent::Resumed { moved_m } => {
                    assert!(moved.is_none(), "one resume");
                    assert_eq!(fixes_after.len(), 1, "after the first fix");
                    moved = Some(moved_m);
                }
                TrackingEvent::Update(_)
                | TrackingEvent::Held { .. }
                | TrackingEvent::Grille { .. } => {}
                other => panic!("unexpected {other:?}"),
            }
        }
        start = end;
    }
    (fixes_before, fixes_after, moved.expect("resumed"))
}

#[test]
fn the_live_locator_follows_the_mic_round_the_seat() {
    let scenario = Scenario::living_room();
    let at_grille = |speaker: Speaker| {
        let source = scenario.speaker(speaker);
        Vec3::new(source.x, source.y + GRILLE_M, source.z)
    };
    let spots = scenario.seat_cluster();
    let mut segments = vec![
        (at_grille(Speaker::Left), 10),
        (at_grille(Speaker::Right), 10),
    ];
    segments.extend(spots.iter().map(|spot| (*spot, 8)));
    let stream = stream_along(&segments);

    // Grille step on the first 20 periods.
    let schedule = ClickSchedule::new(FS);
    let click = click(ClickBand::B, FS);
    let ratio = 1.0 + DRIFT_PPM * 1e-6;
    let capture = |periods: u64| (periods as f64 * schedule.period_samples * ratio) as usize - LOST;
    let (split, grille_end) = (capture(10), capture(20));
    let first = loudest_arrivals(&stream[..split], &click, &schedule);
    let second: Vec<f64> = loudest_arrivals(&stream[split..grille_end], &click, &schedule)
        .into_iter()
        .map(|arrival| arrival + split as f64)
        .collect();
    let grille = grille_result(&first, &second, &schedule, GRILLE_M, FS).expect("grille");
    let spacing = grille_spacing_m(
        &stream[split..grille_end],
        split as f64,
        &click,
        &schedule,
        &grille,
        GRILLE_M,
        FS,
    )
    .expect("spacing");
    assert!((spacing - 2.0).abs() <= 0.02, "spacing {spacing}");

    // The floor plan from the grille alone: left speaker at the origin.
    let left = scenario.speaker(Speaker::Left);
    let geometry = PairGeometry {
        left: [0.0, 0.0],
        right: [spacing, 0.0],
        speaker_height_m: left.z,
        ear_height_m: scenario.seat.z,
        listener_side: [spacing / 2.0, 1.0],
    };
    let mut locator = LiveLocator::new(click, schedule, grille, geometry, FS, grille_end as u64);

    // 20 ms chunks; one chunk sent twice; half a second lost at the fourth spot.
    let gap_start = capture(20 + 3 * 8 + 3);
    let gap = gap_start..gap_start + FS as usize / 2;
    let mut updates = Vec::new();
    let mut start = grille_end;
    while start < stream.len() {
        let end = (start + 960).min(stream.len());
        if !gap.contains(&start) {
            updates.extend(locator.push(start as u64, &stream[start..end]));
            if start == grille_end + 9_600 {
                assert!(locator.push(start as u64, &stream[start..end]).is_empty());
            }
        }
        start = end;
    }

    // Latency is known only modulo a period; this many whole periods separate
    // the locator's period count from the playback's.
    let period_s = schedule.period_samples / f64::from(FS);
    let shift = ((LOST as f64 / ratio + grille.latency_samples[0]) / schedule.period_samples)
        .round() as u64;
    let mut errors_m = Vec::new();
    let mut heard = 0;
    let mut last_period = 0;
    let mut last_heard = None;
    let mut still_spots = vec![false; spots.len()];
    for update in &updates {
        let period = (update.time_s / period_s).round() as u64 + shift;
        assert!(period >= 20, "period {period}");
        let spot = ((period - 20) / 8) as usize;
        if spot >= spots.len() {
            // The clicks have stopped: nothing heard, so no fix and never still.
            assert_eq!(update.ranges_m, [None, None], "period {period}");
            assert!(update.fix.is_none() && !update.still, "period {period}");
            continue;
        }
        last_period = period;
        last_heard = Some(update);
        // The stillness window spans most of a second: three periods.
        let offset = (period - 20) % 8;
        if update.still {
            assert!(offset >= 3, "still right after a move at period {period}");
            still_spots[spot] = true;
        }
        if offset == 0 {
            // The mic just moved: the fix may lag.
            continue;
        }
        heard += 1;
        if let Some(fix) = update.fix {
            let truth = spots[spot];
            errors_m.push((fix.x - (truth.x - left.x)).hypot(fix.y - (truth.y - left.y)));
        }
    }
    errors_m.sort_by(f64::total_cmp);
    let median = errors_m[errors_m.len() / 2];
    let p95 = errors_m[(errors_m.len() * 95).div_ceil(100) - 1];
    let last = last_heard.expect("updates");
    let last_spot = spots[spots.len() - 1];
    let track = last.track.expect("track");
    let track_error =
        (track.x_m - (last_spot.x - left.x)).hypot(track.y_m - (last_spot.y - left.y));
    println!(
        "live: spacing {spacing:.4} m, {} updates, {} fixes of {heard}, median {median:.4} m, p95 {p95:.4} m, final track error {track_error:.4} m, still at {still_spots:?}",
        updates.len(),
        errors_m.len(),
    );
    let heard_periods = updates
        .iter()
        .filter(|update| update.ranges_m.iter().any(Option::is_some))
        .count();
    assert!(heard_periods < 56, "the gap must drop periods");
    assert_eq!(last_period, 20 + 7 * 8 - 1);
    assert!(
        errors_m.len() * 10 >= heard * 9,
        "{} fixes of {heard}",
        errors_m.len()
    );
    assert!(median <= 0.05, "median {median}");
    assert!(p95 <= 0.10, "p95 {p95}");
    // The gap at the fourth spot restarts its window too late to finish.
    for (spot, still) in still_spots.iter().enumerate() {
        assert!(*still || spot == 3, "never still at spot {spot}");
    }
    assert!(track_error <= 0.10, "track error {track_error}");
}

#[test]
fn a_tracking_session_holds_both_grilles_then_follows_the_mic() {
    let scenario = Scenario::living_room();
    let at_grille = |speaker: Speaker| {
        let source = scenario.speaker(speaker);
        Vec3::new(source.x, source.y + GRILLE_M, source.z)
    };
    let spots = scenario.seat_cluster();
    let mut segments = vec![
        (at_grille(Speaker::Left), 11),
        (at_grille(Speaker::Right), 12),
    ];
    segments.extend(spots.iter().map(|spot| (*spot, 8)));
    let stream = stream_along(&segments);
    let schedule = ClickSchedule::new(FS);
    let ratio = 1.0 + DRIFT_PPM * 1e-6;
    let capture = |periods: u64| (periods as f64 * schedule.period_samples * ratio) as usize - LOST;

    let left = scenario.speaker(Speaker::Left);
    let mut tracking = LiveTracking::new(FS, GRILLE_M, left.z, scenario.seat.z);
    let mut events = Vec::new();
    let mut start = 0;
    while start < stream.len() {
        let end = (start + 960).min(stream.len());
        if start == 960 {
            tracking.start_hold(0);
        }
        // The user moves to the right grille, then starts the second hold.
        if start >= capture(11) && events == [TrackingEvent::Held { speaker: 0 }] {
            tracking.start_hold(1);
            events.clear();
        }
        let new = tracking.push(start as u64, &stream[start..end]);
        if start == 0 {
            assert!(new.is_empty(), "nothing before a hold");
        }
        events.extend(new);
        start = end;
    }

    assert_eq!(events[0], TrackingEvent::Held { speaker: 1 });
    let TrackingEvent::Grille { grille, spacing_m } = events[1] else {
        panic!("no grille: {:?}", events[1]);
    };
    assert!((spacing_m - 2.0).abs() <= 0.02, "spacing {spacing_m}");
    assert!(!grille.swapped);

    let period_s = schedule.period_samples / f64::from(FS);
    let shift = ((LOST as f64 / ratio + grille.latency_samples[0]) / schedule.period_samples)
        .round() as u64;
    let (mut errors_m, mut heard) = (Vec::new(), 0);
    for event in &events[2..] {
        let TrackingEvent::Update(update) = event else {
            panic!("unexpected {event:?}");
        };
        let period = (update.time_s / period_s).round() as u64 + shift;
        // Updates start right after the hold, with the mic still at the grille.
        if period < 23 {
            assert!(period >= 21, "period {period}");
            continue;
        }
        let spot = ((period - 23) / 8) as usize;
        if spot >= spots.len() || (period - 23).is_multiple_of(8) {
            continue;
        }
        heard += 1;
        if let Some(fix) = update.fix {
            let truth = spots[spot];
            errors_m.push((fix.x - (truth.x - left.x)).hypot(fix.y - (truth.y - left.y)));
        }
    }
    errors_m.sort_by(f64::total_cmp);
    let median = errors_m[errors_m.len() / 2];
    println!(
        "tracking: spacing {spacing_m:.4} m, {} fixes of {heard}, median {median:.4} m",
        errors_m.len()
    );
    assert!(
        errors_m.len() * 10 >= heard * 9,
        "{} of {heard}",
        errors_m.len()
    );
    assert!(median <= 0.05, "median {median}");

    // Holding the left grille again stops the live updates.
    tracking.start_hold(0);
    let tail = capture(23 + 3 * 8);
    assert!(tracking
        .push(tail as u64, &stream[tail..tail + 960])
        .is_empty());
}

#[test]
fn holds_without_clicks_fail_the_grille() {
    let silence = add_white_noise(&vec![0.0; 300_000], 30.0, 5).expect("noise");
    let mut tracking = LiveTracking::new(FS, GRILLE_M, 1.0, 1.1);
    let mut events = Vec::new();
    tracking.start_hold(0);
    // A one-second gap inside the first hold is filled with silence.
    events.extend(tracking.push(0, &silence[..48_000]));
    events.extend(tracking.push(96_000, &silence[96_000..150_000]));
    tracking.start_hold(1);
    events.extend(tracking.push(150_000, &silence[150_000..]));
    assert_eq!(
        events,
        [
            TrackingEvent::Held { speaker: 0 },
            TrackingEvent::Held { speaker: 1 },
            TrackingEvent::GrilleFailed
        ]
    );
    assert!(tracking.push(300_000, &silence[..960]).is_empty());
}

/// Median floor-plan position of `fixes`.
fn median_fix(fixes: &[Fix]) -> (f64, f64) {
    let median = |mut values: Vec<f64>| {
        values.sort_by(f64::total_cmp);
        values[values.len() / 2]
    };
    (
        median(fixes.iter().map(|fix| fix.x).collect()),
        median(fixes.iter().map(|fix| fix.y).collect()),
    )
}

#[test]
fn a_still_mic_stays_put_across_a_pause() {
    let scenario = Scenario::living_room();
    let (before, after, moved) = across_a_pause(scenario.seat);
    // The fixes at the seat: the mic left the grille ten periods before the pause.
    let before = &before[before.len() - 8..];
    let (bx, by) = median_fix(before);
    let (ax, ay) = median_fix(&after);
    let shift = (ax - bx).hypot(ay - by);
    let spread = |fixes: &[Fix]| {
        fixes
            .iter()
            .map(|fix| (fix.x - bx).hypot(fix.y - by))
            .fold(0.0, f64::max)
    };
    let moved = moved.expect("moved");
    println!(
        "still across a pause: moved {moved:.4} m, median shift {shift:.4} m, {} fixes after, spread {:.4} m before, {:.4} m after",
        after.len(),
        spread(before),
        spread(&after)
    );
    assert!(after.len() >= 9, "{} fixes after", after.len());
    assert!(moved < 0.02, "moved {moved}");
    assert!(shift <= 0.02, "shift {shift}");
}

#[test]
fn a_move_during_the_pause_is_measured() {
    let scenario = Scenario::living_room();
    let seat = scenario.seat;
    let (_, after, moved) = across_a_pause(Vec3::new(seat.x + 0.1, seat.y, seat.z));
    let moved = moved.expect("moved");
    println!(
        "10 cm across a pause: moved {moved:.4} m, {} fixes after",
        after.len()
    );
    assert!((moved - 0.10).abs() <= 0.02, "moved {moved}");
}

#[test]
fn a_pause_cuts_a_hold() {
    let silence = add_white_noise(&vec![0.0; 48_000], 30.0, 5).expect("noise");
    let mut tracking = LiveTracking::new(FS, GRILLE_M, 1.0, 1.1);
    assert_eq!(tracking.resume(0), None, "not paused");
    tracking.start_hold(0);
    tracking.push(0, &silence[..9_600]);
    tracking.pause();
    assert!(tracking.push(9_600, &silence[9_600..]).is_empty());
    assert_eq!(tracking.resume(48_000), Some(TrackingEvent::GrilleFailed));
}
