//! Another output starts to play: its sound begins at once, and nothing of the
//! sound of the output before it is heard.

use super::process_fade::{params, prepared, run, RATE};
use crate::{LiveParams, Route, RouteMode};
use nf_eq::{FilterKind, GlobalEq, ParametricBand};
use std::sync::atomic::Ordering;

fn tone(frames: usize) -> Vec<f32> {
    (0..frames)
        .flat_map(|frame| {
            let t = frame as f32 / RATE as f32;
            let value = 0.2 * (2.0 * std::f32::consts::PI * 60.0 * t).sin();
            [value, value]
        })
        .collect()
}

/// The sound of two outputs that share no filter.
fn two_outputs() -> (LiveParams, LiveParams) {
    let mut speakers = params(true);
    speakers.eq.parametric.bands[0].frequency_hz = 60.0;
    speakers.channel_delay_ms = [3.0, 0.0];
    let mut headphones = params(true);
    headphones.correction.bands = vec![ParametricBand {
        kind: FilterKind::LowShelf,
        frequency_hz: 100.0,
        gain_db: -9.0,
        ..ParametricBand::default()
    }];
    headphones.eq = GlobalEq::default();
    headphones.route = Route {
        channels: [2, 3],
        mode: RouteMode::Left,
        trim_db: -6.0,
        balance: 10,
    };
    (speakers, headphones)
}

#[test]
fn a_new_output_starts_with_its_own_sound_and_no_fade() {
    let (speakers, headphones) = two_outputs();
    let input = tone(RATE as usize / 10);
    let (mut fresh, _keep) = prepared(&headphones);
    let expected = run(&mut fresh, &input);

    let (mut chain, mut publisher) = prepared(&speakers);
    run(&mut chain, &input);
    publisher.publish(&headphones).expect("publish");
    chain.new_output.store(true, Ordering::Release);
    let output = run(&mut chain, &input);
    assert_eq!(chain.channels(), [2, 3]);
    for (frame, (heard, wanted)) in output.iter().zip(&expected).enumerate() {
        assert!(
            (heard - wanted).abs() < 1.0e-6,
            "sample {frame} is {heard}, the new output alone gives {wanted}"
        );
    }
}

#[test]
fn an_output_change_during_a_fade_drops_the_fade_too() {
    let (speakers, headphones) = two_outputs();
    let input = tone(RATE as usize / 10);
    let (mut fresh, _keep) = prepared(&headphones);
    let expected = run(&mut fresh, &input);

    let (mut chain, mut publisher) = prepared(&speakers);
    run(&mut chain, &input);
    // An edit that is still fading in when the output changes.
    let mut edited = speakers.clone();
    edited.eq.parametric.bands[0].gain_db = -20.0;
    edited.correction.bands.clear();
    publisher.publish(&edited).expect("publish");
    run(&mut chain, &input[..64]);
    publisher.publish(&headphones).expect("publish");
    chain.new_output.store(true, Ordering::Release);
    let output = run(&mut chain, &input);
    for (heard, wanted) in output.iter().zip(&expected) {
        assert!((heard - wanted).abs() < 1.0e-6, "{heard} for {wanted}");
    }
}
