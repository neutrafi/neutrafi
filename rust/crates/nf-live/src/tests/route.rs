//! The route: channels, mode, trim and balance, in every listening state.

use super::process_fade::{bits, noise, params, prepared, run, BLOCK, RATE};
use crate::{LiveChain, LiveParams, Route, RouteMode, SharedRoute};
use nf_eq::{Channel, GlobalEq};
use std::sync::atomic::Ordering;

const SECOND: usize = RATE as usize;

fn route(mode: RouteMode, trim_db: f32, balance: i8) -> Route {
    Route {
        mode,
        trim_db,
        balance,
        ..Route::default()
    }
}

/// Correction with one filter on the left side only, no EQ.
fn corrected(route: Route) -> LiveParams {
    let mut params = params(true);
    params.correction.enabled = true;
    params.correction.source = nf_correction::CorrectionSource::Room;
    params.correction.bands = params.eq.parametric.bands.clone();
    params.correction.bands[0].channel = Channel::Left;
    params.correction.bands[0].gain_db = -12.0;
    params.eq = GlobalEq::default();
    params.route = route;
    params
}

fn sine(frames: usize, left: f32, right: f32) -> Vec<f32> {
    (0..frames)
        .flat_map(|frame| {
            let t = frame as f32 / RATE as f32;
            let value = (std::f32::consts::TAU * 1_000.0 * t).sin();
            [left * value, right * value]
        })
        .collect()
}

/// Level of each side over the second half, in dB against a sine of peak 1.
fn levels(samples: &[f32]) -> [f32; 2] {
    let tail = samples[samples.len() / 2..].as_chunks::<2>().0;
    [0, 1].map(|side| {
        let power = tail.iter().map(|frame| frame[side] * frame[side]);
        10.0 * (2.0 * power.sum::<f32>() / tail.len() as f32 + 1.0e-12).log10()
    })
}

fn heard(params: &LiveParams, input: &[f32]) -> [f32; 2] {
    let (mut chain, _) = prepared(params);
    levels(&run(&mut chain, input))
}

fn close(heard: [f32; 2], wanted: [f32; 2]) -> bool {
    let near = |(h, w): (f32, f32)| (h - w).abs() < 0.1 || (h < -100.0 && w < -100.0);
    near((heard[0], wanted[0])) && near((heard[1], wanted[1]))
}

const SILENT: f32 = -120.0;

#[test]
fn a_plain_route_changes_no_bit() {
    let input = noise(SECOND / 5, 3);
    let (mut chain, mut publisher) = prepared(&params(true));
    let (mut same, _) = prepared(&params(true));
    let expected = run(&mut same, &input);
    let mut plain = params(true);
    plain.route = Route::default();
    publisher.publish(&plain).expect("publish");
    assert!(Route::default().is_plain());
    assert_eq!(chain.channels(), [0, 1]);
    // The publish starts the EQ crossfade between two equal engines.
    for (a, b) in run(&mut chain, &input).iter().zip(&expected) {
        assert!((a - b).abs() < 1.0e-6);
    }
}

#[test]
fn a_mode_comes_before_the_correction_of_a_speaker() {
    // The left speaker is 12 dB too loud at 1 kHz, so its filter cuts there.
    let input = sine(SECOND / 2, 0.5, 0.25);
    let (l, r) = (-6.02, -12.04);
    let cases = [
        (RouteMode::Stereo, [l - 12.0, r]),
        (RouteMode::Swap, [r - 12.0, l]),
        // (0.5 + 0.25) / 2
        (RouteMode::Mono, [-8.52 - 12.0, -8.52]),
        (RouteMode::Left, [l - 12.0, SILENT]),
        (RouteMode::Right, [SILENT, r]),
    ];
    for (mode, wanted) in cases {
        let heard = heard(&corrected(route(mode, 0.0, 0)), &input);
        assert!(close(heard, wanted), "{mode:?}: {heard:?} for {wanted:?}");
    }
}

#[test]
fn the_route_stays_when_the_sound_is_compared_bypassed_or_off() {
    let input = sine(SECOND / 2, 0.5, 0.25);
    let left = -6.02 - 3.0;
    let right = -12.04 - 3.0;
    let states: [fn(&mut LiveParams); 3] = [
        |params| params.correction.enabled = false,
        |params| params.bypassed = true,
        |params| (params.bypassed, params.compare) = (true, true),
    ];
    for (index, state) in states.into_iter().enumerate() {
        let mut params = corrected(route(RouteMode::Swap, -3.0, 25));
        state(&mut params);
        // Swapped, 3 dB down, and the left side 6 dB down for a balance of R25.
        let heard = heard(&params, &input);
        let wanted = [right - 6.02, left];
        assert!(close(heard, wanted), "state {index}: {heard:?}");
    }
}

#[test]
fn a_balance_only_turns_the_other_side_down() {
    for balance in -50..=50_i8 {
        let gains = route(RouteMode::Stereo, 0.0, balance).gains();
        let louder = if balance <= 0 { gains[0] } else { gains[1] };
        assert_eq!(louder, 1.0, "{balance}");
        assert!(gains.iter().all(|gain| (0.0..=1.0).contains(gain)));
    }
    assert_eq!(route(RouteMode::Stereo, 0.0, -50).gains(), [1.0, 0.0]);
    assert_eq!(route(RouteMode::Stereo, 0.0, 50).gains(), [0.0, 1.0]);
}

#[test]
fn a_positive_trim_is_heard_and_never_clips() {
    // Automatic headroom does not take the trim back.
    let quiet = sine(SECOND / 2, 0.1, 0.1);
    let plain = heard(&corrected(Route::default()), &quiet);
    let louder = heard(&corrected(route(RouteMode::Stereo, 12.0, 0)), &quiet);
    assert!(close(louder, plain.map(|db| db + 12.0)), "{louder:?}");

    let (mut chain, _) = prepared(&corrected(route(RouteMode::Stereo, 12.0, 0)));
    let ceiling = crate::limiter_ceiling_gain(-0.3);
    for sample in run(&mut chain, &sine(SECOND / 2, 1.0, 1.0)) {
        assert!(sample.abs() <= ceiling, "{sample} is past {ceiling}");
    }
}

/// The largest step between two samples of one side.
fn largest_step(samples: &[f32]) -> f32 {
    let frames = samples.as_chunks::<2>().0;
    let steps = frames
        .iter()
        .zip(&frames[1..])
        .flat_map(|(a, b)| [(b[0] - a[0]).abs(), (b[1] - a[1]).abs()]);
    steps.fold(0.0, f32::max)
}

/// Main switch off, so that a constant input makes every ramp visible.
fn off(route: Route) -> LiveParams {
    let mut params = corrected(route);
    params.correction.enabled = false;
    params
}

#[test]
fn trim_balance_and_mode_ramp_without_a_step() {
    let steady = vec![0.5_f32; SECOND / 5 * 2];
    let cases = [
        (route(RouteMode::Stereo, -24.0, 0), 0.030),
        (route(RouteMode::Stereo, 0.0, 50), 0.030),
        (route(RouteMode::Right, 0.0, 0), 0.010),
    ];
    for (next, seconds) in cases {
        let (mut chain, mut publisher) = prepared(&off(Route::default()));
        run(&mut chain, &steady);
        publisher.publish(&off(next)).expect("publish");
        let output = run(&mut chain, &steady);
        let ramp = (seconds * RATE as f32) as usize;
        let limit = 0.5 / ramp as f32 * 1.02;
        assert!(largest_step(&output) <= limit, "{next:?}");
        // Settled after the ramp and the lookahead of the limiter.
        let settled = &output[(ramp + 100) * 2..];
        assert_eq!(largest_step(settled), 0.0, "{next:?}");
        let gains = next.gains();
        let left = if next.mode == RouteMode::Right {
            0.0
        } else {
            0.5 * gains[0]
        };
        assert!((settled[0] - left).abs() < 1.0e-6, "{next:?}");
    }
}

#[test]
fn a_ramp_that_is_changed_on_its_way_goes_on_from_there() {
    let steady = vec![0.5_f32; BLOCK * 2];
    let (mut chain, mut publisher) = prepared(&off(Route::default()));
    let mut output = run(&mut chain, &steady);
    for trim_db in [-24.0, 6.0, -3.0, 0.0] {
        let next = off(route(RouteMode::Stereo, trim_db, 0));
        publisher.publish(&next).expect("publish");
        output.extend(run(&mut chain, &steady));
    }
    let rest = &output[100 * 2..];
    assert!(largest_step(rest) <= 1.0 / (0.030 * RATE as f32) * 1.02);
}

fn moved(mut route: Route) -> Route {
    route.channels = [2, 3];
    route
}

/// Runs block by block and returns each block with the channels it goes to.
fn blocks(chain: &mut LiveChain, input: &[f32]) -> Vec<([u16; 2], Vec<f32>)> {
    input
        .chunks(BLOCK * 2)
        .map(|block| {
            let output = run(chain, block);
            (chain.channels(), output)
        })
        .collect()
}

#[test]
fn new_channels_get_the_sound_only_after_the_old_ones_are_silent() {
    let steady = vec![0.5_f32; SECOND / 5 * 2];
    let (mut chain, mut publisher) = prepared(&off(Route::default()));
    run(&mut chain, &steady);
    // The other route has a level of its own. It comes with the channels.
    let next = moved(route(RouteMode::Stereo, -6.0, 0));
    publisher.publish(&off(next)).expect("publish");
    let blocks = blocks(&mut chain, &steady);
    let at = blocks.iter().position(|(on, _)| *on == [2, 3]);
    let at = at.expect("the channels changed");
    assert!(blocks[..at].iter().all(|(on, _)| *on == [0, 1]));
    assert!(blocks[at..].iter().all(|(on, _)| *on == [2, 3]));

    let old: Vec<f32> = blocks[..at].iter().flat_map(|(_, b)| b.clone()).collect();
    let new: Vec<f32> = blocks[at..].iter().flat_map(|(_, b)| b.clone()).collect();
    let limit = 0.5 / (0.010 * RATE as f32) * 1.02;
    assert_eq!((old[0] * 100.0).round(), 50.0);
    assert_eq!(old[old.len() - 2..], [0.0, 0.0], "silent when it leaves");
    assert!(new[0].abs() <= limit, "and when it arrives");
    assert!(largest_step(&old) <= limit && largest_step(&new) <= limit);
    let end = new[new.len() - 1];
    assert!((end - 0.5 * crate::db_to_gain(-6.0)).abs() < 1.0e-5);
}

#[test]
fn a_new_mode_that_comes_with_the_channels_does_not_click() {
    // The right speaker is 10 ms late, so its old sound arrives on the new pair.
    let mut params = corrected(Route::default());
    params.channel_delay_ms = [0.0, 10.0];
    let steady = vec![0.5_f32; SECOND / 5 * 2];
    let (mut chain, mut publisher) = prepared(&params);
    run(&mut chain, &steady);
    params.route = moved(route(RouteMode::Left, -6.0, 0));
    publisher.publish(&params).expect("publish");
    let blocks = blocks(&mut chain, &steady);
    let new: Vec<f32> = blocks
        .iter()
        .filter(|(on, _)| *on == [2, 3])
        .flat_map(|(_, block)| block.clone())
        .collect();
    let step = largest_step(&new);
    assert!(step <= 0.5 / (0.010 * RATE as f32) * 1.02, "{step}");
    let [left, right] = [new[new.len() - 2], new[new.len() - 1]];
    assert!((left - 0.5 * crate::db_to_gain(-6.0)).abs() < 1.0e-3 && right.abs() < 1.0e-3);
}

#[test]
fn channels_that_change_back_in_the_fade_just_come_back() {
    let steady = vec![0.5_f32; BLOCK * 2];
    let (mut chain, mut publisher) = prepared(&off(Route::default()));
    let mut output = run(&mut chain, &steady);
    publisher
        .publish(&off(moved(Route::default())))
        .expect("publish");
    output.extend(run(&mut chain, &steady));
    publisher.publish(&off(Route::default())).expect("publish");
    for _ in 0..4 {
        output.extend(run(&mut chain, &steady));
    }
    assert_eq!(chain.channels(), [0, 1]);
    assert!(largest_step(&output[100 * 2..]) <= 0.5 / (0.010 * RATE as f32) * 1.02);
    assert_eq!(output[output.len() - 1], 0.5);
}

#[test]
fn the_process_switch_moves_the_sound_through_silence() {
    // The Windows effect: without the app the sound passes as it came, on the
    // front pair and at its own level.
    let steady = vec![0.5_f32; SECOND / 10 * 2];
    let params = off(moved(route(RouteMode::Stereo, -6.0, 0)));
    let (mut chain, _) = prepared(&params);
    let flag = chain.process_flag();
    assert_eq!(chain.channels(), [2, 3]);
    run(&mut chain, &steady);
    let limit = 0.5 / (0.010 * RATE as f32) * 1.02;
    for on in [false, true] {
        flag.store(on, Ordering::Relaxed);
        assert!(!chain.is_dry());
        let blocks = blocks(&mut chain, &steady);
        for (channels, end) in [([2, 3], 0.25), ([0, 1], 0.5)] {
            let side: Vec<f32> = blocks
                .iter()
                .filter(|(on, _)| *on == channels)
                .flat_map(|(_, block)| block.clone())
                .collect();
            assert!(largest_step(&side) <= limit, "{channels:?} when {on}");
            if (channels == [2, 3]) == on {
                assert!((side[side.len() - 1] - end).abs() < 2.0e-3);
            } else {
                assert_eq!(side[side.len() - 1], 0.0);
            }
        }
        assert_eq!(chain.is_dry(), !on);
    }
}

#[test]
fn off_from_the_start_ignores_the_route() {
    let mut params = off(moved(route(RouteMode::Swap, -6.0, 10)));
    params.process = false;
    let (mut chain, _) = prepared(&params);
    let input = noise(SECOND / 10, 5);
    assert_eq!(chain.channels(), [0, 1]);
    assert!(chain.is_dry());
    assert_eq!(bits(&run(&mut chain, &input)), bits(&input));
}

#[test]
fn a_shared_route_survives_the_trip_and_stays_in_range() {
    let route = Route {
        channels: [6, 31],
        mode: RouteMode::Mono,
        trim_db: -23.9,
        balance: -49,
    };
    let shared = SharedRoute::new(route);
    assert_eq!(shared.get(), route);
    shared.set(Route {
        trim_db: f32::NAN,
        balance: 127,
        ..route
    });
    assert_eq!((shared.get().trim_db, shared.get().balance), (0.0, 50));
    for (trim_db, kept) in [(90.0, 12.0), (-90.0, -24.0), (f32::INFINITY, 0.0)] {
        shared.set(Route { trim_db, ..route });
        assert_eq!(shared.get().trim_db, kept);
    }
}

/// Run by hand for the cost of a block, see REALTIME_AUDIO.md:
/// `cargo test --release -p nf-live the_cost -- --ignored --nocapture`.
#[test]
#[ignore = "a timing, not a check"]
fn the_cost_of_a_block() {
    let input = noise(BLOCK, 9);
    let mut output = vec![0.0; BLOCK * 2];
    let cases = [
        ("plain", Route::default()),
        ("trim and balance", route(RouteMode::Stereo, -3.0, 10)),
        ("mono, trim, balance", route(RouteMode::Mono, -3.0, 10)),
    ];
    for (name, route) in cases {
        let (mut chain, _) = prepared(&corrected(route));
        let mut best = f64::MAX;
        for _ in 0..50 {
            let start = std::time::Instant::now();
            for _ in 0..200 {
                chain.process(&input, &mut output, BLOCK);
                std::hint::black_box(&mut output);
            }
            best = best.min(start.elapsed().as_secs_f64() / 200.0 * 1.0e6);
        }
        println!("{name}: {best:.2} us per block of {BLOCK} frames");
    }
}
