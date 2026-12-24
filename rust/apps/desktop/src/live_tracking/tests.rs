use super::*;
use nf_room::image_source::{add_white_noise, Vec3};
use nf_room::live::ClickSchedule;
use nf_room::locate::{click, ClickBand};
use nf_room::scenario::{apply_clock_drift, Scenario, Speaker};
use std::sync::Mutex;

pub(super) const FS: u32 = 48_000;

/// The phone stream: held at each grille, then at one seat spot. 50 ppm
/// drift and 30 dB noise; the stream starts 7 777 samples into playback.
/// With `pause` samples, the clicks stop after 35 periods and play 8 more
/// periods after the pause.
pub(super) fn phone_stream(scenario: &Scenario, seat: Vec3, pause: usize) -> Vec<f32> {
    let at_grille = |speaker: Speaker| {
        let source = scenario.speaker(speaker);
        Vec3::new(source.x, source.y + GRILLE_DISTANCE_M, source.z)
    };
    let segments = [
        (at_grille(Speaker::Left), 11),
        (at_grille(Speaker::Right), 12),
        (seat, usize::MAX),
    ];
    let schedule = ClickSchedule::new(FS);
    let click = click(ClickBand::B, FS);
    let mut channels = schedule.render(&click, 35);
    let period = schedule.period_samples as usize;
    if pause > 0 {
        let more = schedule.render(&click, 8);
        for (samples, more) in channels.iter_mut().zip(more) {
            samples.resize(35 * period + pause, 0.0);
            samples.extend(more);
        }
    }
    let mut mix = vec![0.0; channels[0].len()];
    let mut start: usize = 0;
    for (mic, periods) in segments {
        let end = start
            .saturating_add(periods.saturating_mul(period))
            .min(channels[0].len());
        for (speaker, channel) in [(Speaker::Left, 0), (Speaker::Right, 1)] {
            let heard = scenario
                .record(speaker, mic, &channels[channel][start..end], None, 0.0)
                .expect("record");
            for (slot, sample) in mix[start..].iter_mut().zip(heard) {
                *slot += sample;
            }
        }
        start = end;
    }
    let noisy = add_white_noise(&apply_clock_drift(&mix, 50.0), 30.0, 3).expect("noise");
    noisy[7_777..].iter().map(|sample| *sample as f32).collect()
}

#[test]
pub(super) fn a_session_turns_the_phone_stream_into_grille_and_positions() {
    let scenario = Scenario::living_room();
    let seat = scenario.seat_cluster()[0];
    let stream = phone_stream(&scenario, seat, 0);
    let left = scenario.speaker(Speaker::Left);
    let notices = Arc::new(Mutex::new(Vec::new()));
    let sink: NoticeSink = {
        let notices = Arc::clone(&notices);
        Arc::new(move |notice| notices.lock().unwrap().push(notice.clone()))
    };
    let worker = TrackingWorker::start(
        TrackingSetup {
            sample_rate: FS,
            speaker_height_m: left.z,
            ear_height_m: scenario.seat.z,
        },
        sink,
    )
    .expect("worker");

    // 20 ms frames, as the phone sends them; the user holds each grille.
    let period = ClickSchedule::new(FS).period_samples;
    for (index, frame) in stream.chunks(960).enumerate() {
        let start = index * 960;
        if start == 960 {
            worker.hold(0);
        }
        if start == (11.5 * period) as usize / 960 * 960 {
            worker.hold(1);
        }
        worker.push(start as u64, frame.to_vec());
    }
    worker.end("stopped");

    let notices = notices.lock().unwrap();
    assert_eq!(notices[0], TrackingNotice::Held { speaker: 0 });
    assert_eq!(notices[1], TrackingNotice::Held { speaker: 1 });
    let TrackingNotice::Grille { spacing_m, swapped } = notices[2] else {
        panic!("no grille: {:?}", notices[2]);
    };
    assert!((spacing_m - 2.0).abs() <= 0.02, "spacing {spacing_m}");
    assert!(!swapped);
    assert_eq!(
        notices.last(),
        Some(&TrackingNotice::Ended {
            reason: "stopped".to_string()
        })
    );
    // The last positions settle on the seat spot.
    let dots: Vec<Dot> = notices
        .iter()
        .filter_map(|notice| match notice {
            TrackingNotice::Position(position) => position.dot,
            _ => None,
        })
        .collect();
    let last = dots.last().expect("dots");
    let error = (last.x_m - (seat.x - left.x)).hypot(last.y_m - (seat.y - left.y));
    assert!(error <= 0.10, "dot {last:?} is {error} m off");
    assert_eq!(last.tracking, Tracking::Ok);

    let update = phone_position(
        "srv_1",
        spacing_m,
        spacing_m,
        &TrackingPosition {
            ranges_m: [None, None],
            dot: Some(*last),
            still: true,
        },
    )
    .expect("phone position");
    assert!(update.x_m > MAP_SPEAKERS_M[0][0] && update.x_m < MAP_SPEAKERS_M[1][0]);
    assert!(update.y_m > MAP_SPEAKERS_M[0][1]);
    assert!(update.still);
}

#[test]
pub(super) fn a_paused_session_resumes_without_new_holds() {
    let scenario = Scenario::living_room();
    let seat = scenario.seat_cluster()[0];
    let pause = 5 * FS as usize + 3_137;
    let stream = phone_stream(&scenario, seat, pause);
    let left = scenario.speaker(Speaker::Left);
    let notices = Arc::new(Mutex::new(Vec::new()));
    let sink: NoticeSink = {
        let notices = Arc::clone(&notices);
        Arc::new(move |notice| notices.lock().unwrap().push(notice.clone()))
    };
    let worker = TrackingWorker::start(
        TrackingSetup {
            sample_rate: FS,
            speaker_height_m: left.z,
            ear_height_m: scenario.seat.z,
        },
        sink,
    )
    .expect("worker");

    let period = ClickSchedule::new(FS).period_samples;
    let capture = |playback: f64| (playback * (1.0 + 50e-6)) as usize - 7_777;
    let pause_at = capture(35.5 * period);
    let resume_at = capture(35.0 * period + pause as f64 - 0.25 * f64::from(FS));
    let mut pushed_while_paused = 0;
    for (index, frame) in stream.chunks(960).enumerate() {
        let start = index * 960;
        if start == 960 {
            worker.hold(0);
        }
        if start == (11.5 * period) as usize / 960 * 960 {
            worker.hold(1);
        }
        if start / 960 == pause_at / 960 {
            worker.pause();
        }
        if start / 960 == resume_at / 960 {
            worker.resume();
        }
        if (pause_at..resume_at).contains(&start) {
            pushed_while_paused += 1;
        }
        worker.push(start as u64, frame.to_vec());
    }
    worker.end("stopped");
    assert!(pushed_while_paused > 200);

    let notices = notices.lock().unwrap();
    let resumed: Vec<usize> = notices
        .iter()
        .enumerate()
        .filter_map(|(index, notice)| {
            matches!(notice, TrackingNotice::Resumed { .. }).then_some(index)
        })
        .collect();
    let [index] = resumed[..] else {
        panic!("resumed at {resumed:?}");
    };
    let TrackingNotice::Resumed {
        moved_m: Some(moved_m),
    } = notices[index]
    else {
        panic!("no distance: {:?}", notices[index]);
    };
    println!("worker resume: moved {moved_m:.4} m");
    assert!(moved_m < 0.02, "moved {moved_m}");
    // Right after the first fix, with no holds since the grille.
    let TrackingNotice::Position(first) = &notices[index - 1] else {
        panic!("not after a fix: {:?}", notices[index - 1]);
    };
    assert!(first.ranges_m.iter().all(Option::is_some));
    assert_eq!(
        notices
            .iter()
            .filter(|notice| matches!(notice, TrackingNotice::Held { .. }))
            .count(),
        2
    );
    assert!(notices[index..]
        .iter()
        .any(|notice| matches!(notice, TrackingNotice::Position(p) if p.dot.is_some())));
    assert_eq!(
        serde_json::to_value(&notices[index]).expect("json"),
        serde_json::json!({ "kind": "resumed", "movedM": moved_m })
    );
    assert_eq!(
        serde_json::to_value(TrackingNotice::Resumed { moved_m: None }).expect("json"),
        serde_json::json!({ "kind": "resumed", "movedM": null })
    );
}

#[test]
pub(super) fn a_kept_session_carries_on_a_new_stream_without_holds() {
    let scenario = Scenario::living_room();
    let seat = scenario.seat_cluster()[0];
    let pause = 5 * FS as usize + 3_137;
    let stream = phone_stream(&scenario, seat, pause);
    let left = scenario.speaker(Speaker::Left);
    let setup = TrackingSetup {
        sample_rate: FS,
        speaker_height_m: left.z,
        ear_height_m: scenario.seat.z,
    };
    let notices_a = Arc::new(Mutex::new(Vec::new()));
    let sink_a: NoticeSink = {
        let notices = Arc::clone(&notices_a);
        Arc::new(move |notice| notices.lock().unwrap().push(notice.clone()))
    };
    let worker_a = TrackingWorker::start(setup, sink_a).expect("worker a");

    let period = ClickSchedule::new(FS).period_samples;
    let capture = |playback: f64| (playback * (1.0 + 50e-6)) as usize - 7_777;
    let pause_at = capture(35.5 * period);
    for (index, frame) in stream.chunks(960).enumerate() {
        let start = index * 960;
        if start >= pause_at {
            break;
        }
        if start == 960 {
            worker_a.hold(0);
        }
        if start == (11.5 * period) as usize / 960 * 960 {
            worker_a.hold(1);
        }
        worker_a.push(start as u64, frame.to_vec());
    }
    let kept = worker_a.end_keeping("disconnected").expect("kept");
    let kept_spacing = kept.spacing_m();
    assert!((kept_spacing - 2.0).abs() <= 0.02, "spacing {kept_spacing}");

    let notices_b = Arc::new(Mutex::new(Vec::new()));
    let sink_b: NoticeSink = {
        let notices = Arc::clone(&notices_b);
        Arc::new(move |notice| notices.lock().unwrap().push(notice.clone()))
    };
    let worker_b = TrackingWorker::start_kept(setup, sink_b, kept).expect("worker b");

    let resume_at = capture(35.0 * period + pause as f64 - 0.25 * f64::from(FS));
    let mut first_b = None;
    for (index, frame) in stream.chunks(960).enumerate() {
        let start = index * 960;
        if start < resume_at {
            continue;
        }
        let first = *first_b.get_or_insert(start);
        worker_b.push((start - first) as u64, frame.to_vec());
    }
    worker_b.end("stopped");

    let notices = notices_b.lock().unwrap();
    let TrackingNotice::Grille { spacing_m, swapped } = notices[0] else {
        panic!("first is not a grille: {:?}", notices[0]);
    };
    assert!((spacing_m - 2.0).abs() <= 0.02, "spacing {spacing_m}");
    assert!(!swapped);
    assert!(
        !notices
            .iter()
            .any(|notice| matches!(notice, TrackingNotice::Held { .. })),
        "holds again: {notices:?}"
    );
    let resumed: Vec<usize> = notices
        .iter()
        .enumerate()
        .filter_map(|(index, notice)| {
            matches!(notice, TrackingNotice::Resumed { .. }).then_some(index)
        })
        .collect();
    let [index] = resumed[..] else {
        panic!("resumed at {resumed:?}");
    };
    let TrackingNotice::Resumed {
        moved_m: Some(moved_m),
    } = notices[index]
    else {
        panic!("no distance: {:?}", notices[index]);
    };
    println!("kept session: moved {moved_m:.4} m");
    assert!(moved_m < 0.02, "moved {moved_m}");
    assert!(
        notices[index..]
            .iter()
            .any(|notice| matches!(notice, TrackingNotice::Position(p) if p.dot.is_some())),
        "no dot after the resume"
    );
}

#[test]
pub(super) fn a_session_without_a_grille_keeps_nothing() {
    let scenario = Scenario::living_room();
    let seat = scenario.seat_cluster()[0];
    let stream = phone_stream(&scenario, seat, 0);
    let left = scenario.speaker(Speaker::Left);
    let notices = Arc::new(Mutex::new(Vec::new()));
    let sink: NoticeSink = {
        let notices = Arc::clone(&notices);
        Arc::new(move |notice| notices.lock().unwrap().push(notice.clone()))
    };
    let worker = TrackingWorker::start(
        TrackingSetup {
            sample_rate: FS,
            speaker_height_m: left.z,
            ear_height_m: scenario.seat.z,
        },
        sink,
    )
    .expect("worker");
    for (index, frame) in stream.chunks(960).enumerate().take(10) {
        worker.push(index as u64 * 960, frame.to_vec());
    }
    assert!(worker.end_keeping("disconnected").is_none());
}

#[test]
pub(super) fn chunk_sender_feeds_the_worker() {
    let notices = Arc::new(Mutex::new(Vec::new()));
    let sink: NoticeSink = {
        let notices = Arc::clone(&notices);
        Arc::new(move |notice| notices.lock().unwrap().push(notice.clone()))
    };
    let worker = TrackingWorker::start(
        TrackingSetup {
            sample_rate: FS,
            speaker_height_m: 1.0,
            ear_height_m: 1.1,
        },
        sink,
    )
    .expect("worker");
    let mut send = worker.chunk_sender();
    send(0, vec![0.0; 960]);
    worker.end("done");

    let notices = notices.lock().unwrap();
    assert!(notices.contains(&TrackingNotice::Ended {
        reason: "done".to_string()
    }));
}

#[test]
pub(super) fn phone_positions_follow_the_map_speakers() {
    let at = |x_m: f64, y_m: f64| TrackingPosition {
        ranges_m: [Some(1.0), Some(1.0)],
        dot: Some(Dot {
            x_m,
            y_m,
            uncertainty_m: 0.05,
            tracking: Tracking::Searching,
        }),
        still: false,
    };
    let [left, right] = MAP_SPEAKERS_M;
    let spacing = 2.0;
    let on_left = phone_position("srv_1", spacing, spacing, &at(0.0, 0.0)).expect("left");
    assert_eq!((on_left.x_m, on_left.y_m), (left[0], left[1]));
    let on_right = phone_position("srv_1", spacing, spacing, &at(spacing, 0.0)).expect("right");
    assert!((on_right.x_m - right[0]).abs() < 1e-9);
    let scale = (right[0] - left[0]) / spacing;
    assert!((on_right.uncertainty_m - 0.05 * scale).abs() < 1e-9);
    // One spacing in front of the speakers' midpoint is the map's seat.
    let seat =
        phone_position("srv_1", spacing, spacing, &at(spacing / 2.0, spacing)).expect("seat");
    assert!((seat.x_m - MAP_SEAT_M[0]).abs() < 1e-9);
    assert!((seat.y_m - MAP_SEAT_M[1]).abs() < 1e-9);
    assert_eq!(on_right.tracking, Tracking::Searching);
    // Speakers 1.8 m apart and the seat 3 m away: the depth of the seat puts it there too.
    let deep = phone_position("srv_1", 1.8, 3.0, &at(0.9, 3.0)).expect("deep");
    assert!((deep.x_m - MAP_SEAT_M[0]).abs() < 1e-9);
    assert!((deep.y_m - MAP_SEAT_M[1]).abs() < 1e-9);
    // Positions off the map are kept on its edge.
    let far = phone_position("srv_1", spacing, spacing, &at(-5.0, 9.0)).expect("far");
    assert_eq!((far.x_m, far.y_m), (0.0, MAP_SIZE_M[1]));
    let no_dot = TrackingPosition {
        dot: None,
        ..at(0.0, 0.0)
    };
    assert!(phone_position("srv_1", spacing, spacing, &no_dot).is_none());
    assert!(phone_position("srv_1", 0.0, spacing, &at(0.0, 0.0)).is_none());
    assert!(phone_position("srv_1", spacing, 0.0, &at(0.0, 0.0)).is_none());
}
