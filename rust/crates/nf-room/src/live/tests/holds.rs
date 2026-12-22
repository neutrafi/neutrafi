use super::*;

/// Just before the grille of `speaker`, `distance_m` away.
fn before(speaker: Speaker, distance_m: f64) -> Vec3 {
    let source = Scenario::living_room().speaker(speaker);
    Vec3::new(source.x, source.y + distance_m, source.z)
}

/// Push `chunk` over and over for `seconds`, asking for the right hold as
/// soon as the left one is in. Returns the events with their time in seconds.
fn events_over(chunk: &[f64], seconds: f64) -> Vec<(f64, TrackingEvent)> {
    let mut tracking = LiveTracking::new(FS, GRILLE_M, 1.0, 1.1);
    let mut events = Vec::new();
    let mut start = 0;
    tracking.start_hold(0);
    while (start as f64) < seconds * f64::from(FS) {
        for event in tracking.push(start as u64, chunk) {
            if event == (TrackingEvent::Held { speaker: 0 }) {
                tracking.start_hold(1);
            }
            events.push((start as f64 / f64::from(FS), event));
        }
        start += chunk.len();
    }
    events
}

#[test]
fn silence_never_finds_a_speaker() {
    let silence = add_white_noise(&vec![0.0; 14_400], 30.0, 5).expect("noise");
    let events = events_over(&silence, 80.0);
    let [(at, TrackingEvent::GrilleFailed)] = events[..] else {
        panic!("events {events:?}");
    };
    assert!((61.0..65.0).contains(&at), "failed after {at} s");
}

#[test]
fn the_right_speaker_is_not_found_while_the_mic_stays_at_the_left() {
    let stream = stream_along(&[(before(Speaker::Left, GRILLE_M), 8)]);
    // Two whole periods from the middle repeat without a seam.
    let period = (ClickSchedule::new(FS).period_samples * (1.0 + DRIFT_PPM * 1e-6)) as usize;
    let events: Vec<TrackingEvent> = events_over(&stream[2 * period..4 * period], 80.0)
        .into_iter()
        .map(|(_, event)| event)
        .collect();
    assert_eq!(
        events,
        [
            TrackingEvent::Held { speaker: 0 },
            TrackingEvent::GrilleFailed
        ]
    );
}

#[test]
fn a_hold_waits_until_the_mic_is_at_the_speaker() {
    let scenario = Scenario::living_room();
    // From the seat to the left speaker, a while there with a hand that moves
    // a little, and over to the right one.
    let mut segments = vec![(scenario.seat, 15), (before(Speaker::Left, 0.8), 3)];
    segments.extend([0.03, 0.02, 0.01, 0.02, 0.03, 0.02].map(|m| (before(Speaker::Left, m), 3)));
    segments.extend([(scenario.seat, 25), (before(Speaker::Right, 0.6), 3)]);
    segments.extend([0.01, 0.02, 0.03, 0.02, 0.01].map(|m| (before(Speaker::Right, m), 3)));
    segments.push((scenario.seat, 8));
    let stream = stream_along(&segments);
    let period = ClickSchedule::new(FS).period_samples;
    let left = scenario.speaker(Speaker::Left);
    let mut tracking = LiveTracking::new(FS, GRILLE_M, left.z, scenario.seat.z);
    tracking.start_hold(0);
    let (mut found, mut spacing, mut errors_m) = (Vec::new(), 0.0, Vec::new());
    for (index, chunk) in stream.chunks(960).enumerate() {
        let now = (((index + 1) * 960 + LOST) as f64 / period) as u64;
        for event in tracking.push(index as u64 * 960, chunk) {
            match event {
                TrackingEvent::Held { speaker } => {
                    found.push((speaker, now));
                    if speaker == 0 {
                        tracking.start_hold(1);
                    }
                }
                TrackingEvent::Grille { grille, spacing_m } => {
                    println!("{:.2} ppm", (grille.clock_ratio - 1.0) * 1e6);
                    assert!(((grille.clock_ratio - 1.0) * 1e6 - DRIFT_PPM).abs() < 5.0);
                    spacing = spacing_m;
                }
                // From the seat, two periods after the mic got there.
                TrackingEvent::Update(LiveUpdate { fix: Some(fix), .. }) if now > 81 => {
                    let seat = scenario.seat;
                    errors_m.push((fix.x - (seat.x - left.x)).hypot(fix.y - (seat.y - left.y)));
                }
                TrackingEvent::Update(_) => {}
                other => panic!("unexpected {other:?}"),
            }
        }
    }
    println!("found {found:?}, spacing {spacing:.4} m, errors {errors_m:.3?}");
    let [(0, left), (1, right)] = found[..] else {
        panic!("found {found:?}");
    };
    // Eight clicks from one place are enough: periods 18 to 25 and 64 to 71.
    assert!((25..=30).contains(&left), "left found in period {left}");
    assert!((71..=76).contains(&right), "right found in period {right}");
    assert!((spacing - 2.0).abs() <= 0.03, "spacing {spacing}");
    assert!(errors_m.len() >= 4, "{} fixes", errors_m.len());
    assert!(errors_m.iter().all(|error| *error <= 0.1), "{errors_m:?}");
}

#[test]
fn a_later_channel_is_measured_and_not_taken_for_distance() {
    let schedule = ClickSchedule::new(FS);
    let period = schedule.period_samples as usize;
    let mut channels = schedule.render(&click(ClickBand::B, FS), 24);
    // The right speaker is set 2 ms later, as time alignment does.
    channels[1].splice(0..0, vec![0.0; 96]);
    channels[1].truncate(channels[0].len());
    let grille = [Speaker::Left, Speaker::Right].map(|side| before(side, GRILLE_M));
    let stream = record_along(&channels, &[(grille[0], 12 * period), (grille[1], 0)]);
    let split = 12 * period - LOST;
    let (grille, spacing) = grille_from(&stream, split, stream.len()).expect("grille");
    let later = grille.latency_samples[1] - grille.latency_samples[0];
    println!("right is {later:.1} samples later, spacing {spacing:.4} m");
    assert!((later - 96.0).abs() < 4.0, "later {later}");
    assert!((spacing - 2.0).abs() <= 0.03, "spacing {spacing}");
}

#[test]
fn a_gap_inside_a_hold_is_waited_out() {
    let stream = stream_along(&[(before(Speaker::Left, GRILLE_M), 30)]);
    for gap in [48_000, 200_000] {
        let mut tracking = LiveTracking::new(FS, GRILLE_M, 1.0, 1.1);
        tracking.start_hold(0);
        assert!(tracking.push(0, &stream[..96_000]).is_empty());
        let after = &stream[96_000..];
        let from = 96_000 + gap;
        // The eight periods a hold needs are not there yet.
        assert!(tracking.push(from as u64, &after[..96_000]).is_empty());
        assert_eq!(
            tracking.push((from + 96_000) as u64, &after[96_000..]),
            [TrackingEvent::Held { speaker: 0 }],
            "gap {gap}"
        );
    }
}
