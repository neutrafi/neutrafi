//! The four listening states: On, Compare, Bypass and Off, and the fades
//! between them.

use super::process_fade::{noise, params, run, BLOCK, RATE};
use crate::{build_live_chain, LiveChain, LiveChainPublisher, LiveParams};
use nf_correction::{CorrectionSettings, CorrectionSource};
use nf_eq::{Channel, FilterKind, GlobalEq, ParametricBand};

fn band(frequency_hz: f32, gain_db: f32, channel: Channel) -> ParametricBand {
    ParametricBand {
        enabled: true,
        kind: FilterKind::Peaking,
        frequency_hz,
        gain_db,
        q: 1.0,
        channel,
    }
}

/// A chain with everything that can change the sound: a correction with boosts
/// on one side, a design preamp, a channel delay, a target, and a strong EQ.
fn loaded() -> LiveParams {
    let mut loaded = params(true);
    loaded.correction = CorrectionSettings {
        enabled: true,
        source: CorrectionSource::Headphone,
        bands: vec![
            band(80.0, 5.0, Channel::Left),
            band(1_000.0, -4.0, Channel::Both),
            band(9_000.0, 3.0, Channel::Both),
        ],
        preamp_db: -7.0,
    };
    loaded.target = vec![ParametricBand {
        kind: FilterKind::LowShelf,
        ..band(105.0, 4.0, Channel::Both)
    }];
    loaded.eq.preamp_db = -2.0;
    loaded.eq.parametric.bands = vec![
        band(60.0, 9.0, Channel::Both),
        band(3_000.0, -8.0, Channel::Right),
        band(12_000.0, 6.0, Channel::Both),
    ];
    loaded
}

fn off(mut params: LiveParams) -> LiveParams {
    params.correction.enabled = false;
    params
}

fn bypassed(mut params: LiveParams) -> LiveParams {
    params.bypassed = true;
    params
}

fn comparing(mut params: LiveParams) -> LiveParams {
    params.bypassed = true;
    params.compare = true;
    params
}

fn at_rate(params: &LiveParams, rate: u32) -> (LiveChain, LiveChainPublisher) {
    let (mut chain, publisher) = build_live_chain(params, rate).expect("chain");
    chain.prepare(f64::from(rate), BLOCK);
    (chain, publisher)
}

/// A stereo sine at `amplitude`, `frames` long from frame `start`.
fn sine(hz: f32, amplitude: f32, start: usize, frames: usize) -> Vec<f32> {
    (start..start + frames)
        .flat_map(|frame| {
            let cycles = f64::from(hz) * frame as f64 / f64::from(RATE);
            let value = amplitude * (std::f64::consts::TAU * cycles).sin() as f32;
            [value, value]
        })
        .collect()
}

fn peak(samples: &[f32]) -> f32 {
    samples
        .iter()
        .fold(0.0, |max, sample| max.max(sample.abs()))
}

fn largest_step(samples: &[f32]) -> f32 {
    samples
        .windows(3)
        .map(|w| (w[2] - w[0]).abs())
        .fold(0.0, f32::max)
}

/// The first sample that is not bit for bit the input, delayed by `latency`.
fn first_change(output: &[f32], input: &[f32], latency: usize) -> Option<(usize, f32, f32)> {
    let pairs = output[latency..].iter().zip(input).enumerate();
    pairs
        .map(|(index, (out, original))| (index, *out, *original))
        .find(|(_, out, original)| out.to_bits() != original.to_bits())
}

#[test]
fn off_plays_the_input_sample_for_sample() {
    for rate in [44_100, 48_000, 96_000] {
        let (mut chain, mut publisher) = at_rate(&off(loaded()), rate);
        let latency = chain.latency_samples() * 2;
        assert_eq!(
            latency,
            crate::limiter_lookahead_samples(f64::from(rate)) * 2,
            "only the limiter delays the sound"
        );
        let mut input = noise(rate as usize / 5, 5);
        // Up to just below the limiter ceiling, over the whole band. Each tone
        // swells in and out, so the joins add no peak of their own.
        for hz in [30.0, 997.0, 7_350.0, 15_100.0] {
            let frames = rate as usize / 10;
            for frame in 0..frames {
                let swell = (std::f32::consts::PI * frame as f32 / frames as f32).sin();
                let turns = hz * frame as f64 / f64::from(rate);
                let value = 0.95 * swell * (std::f64::consts::TAU * turns).sin() as f32;
                input.extend([value, -0.3 * value]);
            }
        }
        let output = run(&mut chain, &input);
        assert_eq!(first_change(&output, &input, latency), None, "{rate} Hz");

        // Editing the EQ, the correction and its timing while off is silent.
        let mut edited = off(loaded());
        edited.eq.preamp_db = -12.0;
        edited.eq.parametric.bands.pop();
        edited.target.pop();
        edited.correction.preamp_db = -14.0;
        edited.channel_delay_ms = [0.0, 3.0];
        publisher.publish(&edited).expect("publish");
        let more = noise(rate as usize / 5, 6);
        let output = run(&mut chain, &more);
        assert_eq!(
            first_change(&output, &more, latency),
            None,
            "{rate} Hz after an edit"
        );
    }
}

#[test]
fn on_without_a_correction_or_an_eq_is_sample_exact() {
    let mut flat = params(true);
    flat.eq = GlobalEq::default();
    let (mut chain, _publisher) = at_rate(&flat, RATE);
    let input = noise(RATE as usize / 2, 8);
    let output = run(&mut chain, &input);
    let latency = chain.latency_samples() * 2;
    assert_eq!(first_change(&output, &input, latency), None);
}

#[test]
fn bypass_plays_the_input_at_the_preamp_without_the_eq() {
    let (mut chain, _publisher) = at_rate(&bypassed(loaded()), RATE);
    let input = noise(RATE as usize / 4, 9);
    let output = run(&mut chain, &input);
    let latency = chain.latency_samples() * 2;
    let preamp = chain.correction().bank().preamp_linear();
    assert!(preamp < 0.5);
    for (out, original) in output[latency..].iter().zip(&input) {
        assert!((out - original * preamp).abs() < 1.0e-6);
    }
}

#[test]
fn compare_takes_out_the_correction_and_keeps_the_eq() {
    let mut playing = loaded();
    // Without automatic headroom both sides share every gain but the filters.
    playing.auto_headroom = false;
    let level = |params: &LiveParams, hz: f32, channel: usize| {
        let (mut chain, _publisher) = at_rate(params, RATE);
        let output = run(&mut chain, &sine(hz, 0.05, 0, RATE as usize));
        let tail: Vec<f32> = output[RATE as usize..]
            .iter()
            .skip(channel)
            .step_by(2)
            .copied()
            .collect();
        let power = tail.iter().map(|s| f64::from(s * s)).sum::<f64>() / tail.len() as f64;
        10.0 * power.log10() as f32
    };
    let (chain, _publisher) = at_rate(&playing, RATE);
    let bank = *chain.correction().bank();
    let mut with_eq = playing.clone();
    with_eq.correction.enabled = true;
    for hz in [60.0, 1_000.0, 3_000.0, 12_000.0] {
        for channel in 0..2 {
            let on = level(&playing, hz, channel);
            let compared = level(&comparing(playing.clone()), hz, channel);
            let correction = bank.channel_filter_response_db(channel, hz);
            assert!(
                (on - compared - correction).abs() < 0.05,
                "{hz} Hz channel {channel}: {on} against {compared}, correction {correction}"
            );
            let eq = chain.eq().channel_response_db(channel, hz);
            let plain = level(&bypassed(playing.clone()), hz, channel);
            assert!(
                (compared - plain - eq).abs() < 0.05,
                "{hz} Hz channel {channel}: {compared} against {plain}, EQ {eq}"
            );
        }
    }
}

#[test]
fn every_change_of_state_fades_without_a_step_or_a_bump() {
    let states = [
        ("on", loaded()),
        ("compare", comparing(loaded())),
        ("bypass", bypassed(loaded())),
        ("off", off(loaded())),
    ];
    for (from_name, from) in &states {
        for (to_name, to) in &states {
            // A tone where the EQ boosts most, and one it does not touch.
            for hz in [60.0, 400.0] {
                let (mut chain, mut publisher) = at_rate(from, RATE);
                let frames = RATE as usize / 2;
                let before = run(&mut chain, &sine(hz, 0.4, 0, frames));
                publisher.publish(to).expect("publish");
                let across = run(&mut chain, &sine(hz, 0.4, frames, frames));
                let settled = RATE as usize / 2;
                let (start, end) = (&before[settled..], &across[settled..]);
                let loudest = peak(start).max(peak(end));
                assert!(
                    peak(&across) <= loudest * 1.02,
                    "{from_name} to {to_name} at {hz} Hz: {} above {loudest}",
                    peak(&across)
                );
                // The tone's own slope plus the slope of a 10 ms ramp.
                let fade = RATE as f32 / 100.0;
                let allowed =
                    largest_step(start).max(largest_step(end)) * 1.1 + 2.0 * loudest / fade;
                let joined: Vec<f32> = [&before[before.len() - 4..], &across].concat();
                assert!(
                    largest_step(&joined) <= allowed,
                    "{from_name} to {to_name} at {hz} Hz: {} above {allowed}",
                    largest_step(&joined)
                );
            }
        }
    }
}

#[test]
fn coming_back_from_a_bypass_needs_no_warm_up() {
    let input = noise(RATE as usize / 2, 11);
    let tail = noise(RATE as usize / 2, 12);
    let (mut reference, _publisher) = at_rate(&loaded(), RATE);
    run(&mut reference, &input);
    let expected = run(&mut reference, &tail);
    let (mut chain, mut publisher) = at_rate(&loaded(), RATE);
    publisher.publish(&bypassed(loaded())).expect("publish");
    run(&mut chain, &input);
    publisher.publish(&loaded()).expect("publish");
    let output = run(&mut chain, &tail);
    // The fade back lasts 10 ms, plus the limiter lookahead.
    let settled = RATE as usize / 50 * 2;
    for (index, (out, want)) in output[settled..]
        .iter()
        .zip(&expected[settled..])
        .enumerate()
    {
        assert!((out - want).abs() < 1.0e-5, "{index}: {out} against {want}");
    }
}

/// Stereo frames that hold `level`.
fn steady(level: f32, frames: usize) -> Vec<f32> {
    vec![level; frames * 2]
}

#[test]
fn the_original_sound_ignores_the_ceiling_of_the_profile() {
    let mut low = params(true);
    low.eq = GlobalEq::default();
    low.limiter_ceiling_dbfs = -6.0;
    // -1 dBFS, far above that ceiling.
    let input = sine(997.0, 0.891, 0, RATE as usize / 2);
    for (name, original) in [("off", off(low.clone())), ("bypass", bypassed(low.clone()))] {
        // From the start, and after the profile's sound played.
        for start in [&original, &low] {
            let (mut chain, mut publisher) = at_rate(start, RATE);
            run(&mut chain, &steady(0.0, RATE as usize / 10));
            publisher.publish(&original).expect("publish");
            run(&mut chain, &steady(0.0, RATE as usize / 10));
            let output = run(&mut chain, &input);
            let latency = chain.latency_samples() * 2;
            assert_eq!(first_change(&output, &input, latency), None, "{name}");
        }
    }
    // Both sides of a comparison keep it, so only the correction differs.
    for playing in [low.clone(), comparing(low)] {
        let (mut chain, _publisher) = at_rate(&playing, RATE);
        let output = run(&mut chain, &input);
        assert!(peak(&output[RATE as usize / 2..]) < 0.502);
    }
}

#[test]
fn the_ceiling_moves_no_faster_than_the_sound_it_belongs_to() {
    let mut low = params(true);
    low.eq = GlobalEq::default();
    low.limiter_ceiling_dbfs = -6.0;
    let level = 0.9;
    let second = RATE as usize;
    let (mut chain, mut publisher) = at_rate(&off(low.clone()), RATE);
    let original = run(&mut chain, &steady(level, second));
    assert_eq!(original[original.len() - 1], level);
    publisher.publish(&low).expect("on");
    let on = run(&mut chain, &steady(level, second));
    assert!((on[on.len() - 1] - 0.5).abs() < 0.002, "limited to -6 dB");
    publisher.publish(&off(low)).expect("off");
    let back = run(&mut chain, &steady(level, second));
    assert_eq!(back[back.len() - 1], level);

    // 10 ms from the default ceiling to -6 dB. The guards of the limiter bend
    // that line a little where it starts.
    let fade = RATE as f32 / 100.0;
    let allowed = (0.966 - 0.501) / fade * 1.25;
    let joined: Vec<f32> = [&original[original.len() - 4..], &on, &back].concat();
    let step = largest_step(&joined);
    assert!(step <= allowed, "a step of {step}, allowed {allowed}");
}
