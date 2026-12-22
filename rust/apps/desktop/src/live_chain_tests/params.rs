//! Rebuilding the live chain from `LiveParams`: a rebuilt chain must play the
//! same bits as the desktop chain, and publishing must reach the running chain.

use super::*;
use crate::check_commands::{CheckDevice, CheckSettings};
use crate::correction_commands::tests::{night_room_profile, room_profile};
use nf_live::{
    build_live_chain, check_version, LiveChainPublisher, LiveParams, LIVE_PARAMS_VERSION,
};

const BLOCK: usize = 512;

/// Deterministic interleaved stereo noise in -0.5..0.5, `frames` long.
fn noise(frames: usize, seed: u32) -> Vec<f32> {
    let mut state = seed.wrapping_mul(2_654_435_761).wrapping_add(1);
    (0..frames * 2)
        .map(|_| {
            state ^= state << 13;
            state ^= state >> 17;
            state ^= state << 5;
            state as f32 / u32::MAX as f32 - 0.5
        })
        .collect()
}

fn bits(samples: &[f32]) -> Vec<u32> {
    samples.iter().map(|sample| sample.to_bits()).collect()
}

/// Process `input` in blocks, as the audio thread does, and return the output
/// bits. Every block runs without allocating.
fn run(chain: &mut LiveChain, input: &[f32]) -> Vec<u32> {
    let mut output = vec![0.0_f32; input.len()];
    for (src, dst) in input.chunks(BLOCK * 2).zip(output.chunks_mut(BLOCK * 2)) {
        assert_no_alloc(|| chain.process(src, dst, src.len() / 2));
    }
    bits(&output)
}

fn prepared(params: &LiveParams, rate: u32) -> (LiveChain, LiveChainPublisher) {
    let (mut chain, publisher) = build_live_chain(params, rate).expect("live chain");
    chain.prepare(f64::from(rate), BLOCK);
    (chain, publisher)
}

/// Settings each equivalence case plays, applied before the session starts.
type Case = (&'static str, fn(&mut CorrectionControl));

fn cases() -> Vec<Case> {
    vec![
        ("flat", |_| {}),
        ("room with Night", |control| {
            control
                .apply_profile(&night_room_profile(0.6))
                .expect("profile");
            control.set_night_volume(0.2);
        }),
        ("EQ boost with compare offset", |control| {
            control.set_eq(peak_eq(6.0));
            control.set_compare_offset(Some(4.0)).expect("offset");
        }),
        ("channel delay", |control| {
            control.set_channel_delay([0.0, 1.5]).expect("delay");
        }),
        ("check emulation", |control| {
            control
                .check
                .set(CheckSettings {
                    device: Some(CheckDevice::BuiltIn {
                        id: "phone".to_string(),
                    }),
                    ..CheckSettings::default()
                })
                .expect("check");
        }),
        ("bypass on", |control| {
            control.set_eq(peak_eq(6.0));
            control.set_bypass(true);
        }),
        ("compare without the correction", |control| {
            control
                .apply_profile(&room_profile("compare"))
                .expect("profile");
            control.set_eq(peak_eq(6.0));
            control.set_compare(true);
        }),
        ("correction off", |control| {
            control.set_eq(peak_eq(6.0));
            control.set_enabled(false).expect("off");
        }),
        ("everything", |control| {
            control
                .apply_profile(&room_profile("all"))
                .expect("profile");
            control.set_eq(peak_eq(3.0));
            control.set_compare_offset(Some(-2.0)).expect("offset");
            control.set_channel_delay([1.0, 0.0]).expect("delay");
            control.set_bypass(true);
            control
                .check
                .set(CheckSettings {
                    device: Some(CheckDevice::BuiltIn {
                        id: "car".to_string(),
                    }),
                    ..CheckSettings::default()
                })
                .expect("check");
        }),
    ]
}

#[test]
pub(super) fn rebuilt_chain_plays_the_same_bits_as_the_desktop_chain() {
    for (name, configure) in cases() {
        // One set of params, built once, plays at every rate.
        let mut source = CorrectionControl::default();
        configure(&mut source);
        let params = source.live_params();
        for rate in [44_100_u32, 48_000, 96_000] {
            let mut control = CorrectionControl::default();
            configure(&mut control);
            let runtime = control.prepare_session(rate).expect("session");
            let mut desktop = LiveChain::new(runtime);
            desktop.prepare(f64::from(rate), BLOCK);
            let (mut rebuilt, _) = prepared(&params, rate);
            let input = noise(rate as usize / 2, 7);
            assert!(
                run(&mut desktop, &input) == run(&mut rebuilt, &input),
                "{name} at {rate} Hz"
            );
        }
    }
}

#[test]
pub(super) fn correction_off_plays_the_input_bits_with_a_profile_and_an_eq_loaded() {
    let mut control = CorrectionControl::default();
    control
        .apply_profile(&room_profile("off"))
        .expect("profile");
    control.set_channel_delay([1.0, 0.0]).expect("delay");
    control.set_eq(peak_eq(6.0));
    control.set_enabled(false).expect("off");
    let mut chain = LiveChain::new(control.prepare_session(RATE).expect("session"));
    chain.prepare(f64::from(RATE), BLOCK);
    let input = noise(RATE as usize / 2, 3);
    let output = run(&mut chain, &input);
    // The limiter looks ahead, which delays the sound and changes nothing else.
    let late = chain.latency_samples() * 2;
    assert!(output[late..] == bits(&input)[..input.len() - late]);
}

#[test]
pub(super) fn a_route_plays_alone_on_an_output_with_nothing_else_to_play() {
    let route = nf_live::Route {
        mode: nf_live::RouteMode::Swap,
        trim_db: -6.0,
        ..nf_live::Route::default()
    };
    let gain = nf_live::db_to_gain(route.trim_db);
    // How far the output is from the input with the route and nothing else.
    let rest = |has_eq: bool, enabled: bool| {
        let mut control = CorrectionControl::default();
        if has_eq {
            control.set_eq_of("dac", peak_eq(6.0));
        }
        control.set_enabled(enabled).expect("switch");
        control.set_routes([("dac".to_string(), route)].into(), None);
        let params = control.live_params_of("dac");
        assert!(params.process);
        let (mut chain, _) = prepared(&params, RATE);
        let input = noise(RATE as usize / 4, 5);
        let output = run(&mut chain, &input);
        let heard = output[chain.latency_samples() * 2..].chunks(2);
        heard
            .zip(input.chunks(2))
            .fold(0.0_f32, |rest, (out, put)| {
                let left = f32::from_bits(out[0]) - put[1] * gain;
                let right = f32::from_bits(out[1]) - put[0] * gain;
                rest.max(left.abs()).max(right.abs())
            })
    };
    assert!(rest(false, true) < 1e-6, "never used");
    assert!(rest(false, false) < 1e-6, "never used, Correction off");
    assert!(rest(true, false) < 1e-6, "Correction off");
    assert!(rest(true, true) > 0.01, "the EQ plays with Correction on");
}

#[test]
pub(super) fn publishing_reaches_the_running_chain_after_the_crossfade() {
    let first = CorrectionControl::default();
    let params_a = first.live_params();
    let mut second = CorrectionControl::default();
    second.apply_profile(&room_profile("b")).expect("profile");
    second.set_eq(peak_eq(3.0));
    let params_b = second.live_params();

    let (mut running, mut publisher) = prepared(&params_a, RATE);
    run(&mut running, &noise(RATE as usize / 4, 1));
    publisher.publish(&params_b).expect("publish");
    let (mut fresh, _) = prepared(&params_b, RATE);

    // The fades last 10 ms; EQ filter memory matches a fresh chain from ~17 ms, so 20 ms.
    let tail = noise(RATE as usize / 2, 2);
    let from_running = run(&mut running, &tail);
    let from_fresh = run(&mut fresh, &tail);
    let settled = RATE as usize / 50 * 2;
    assert!(from_running[settled..] == from_fresh[settled..]);
}

#[test]
pub(super) fn process_off_passes_the_input_through_bit_for_bit() {
    let mut control = CorrectionControl::default();
    control.set_eq(peak_eq(6.0));
    let mut params = control.live_params();
    params.process = false;
    let (mut chain, mut publisher) = prepared(&params, RATE);
    let input = noise(RATE as usize / 4, 3);
    assert!(run(&mut chain, &input) == bits(&input));

    params.process = true;
    publisher.publish(&params).expect("publish");
    assert!(run(&mut chain, &input) != bits(&input));
}

#[test]
pub(super) fn live_params_survive_a_serde_round_trip() {
    let mut control = CorrectionControl::default();
    cases().last().expect("case").1(&mut control);
    control.prepare_session(RATE).expect("session");
    let params = control.live_params();
    let text = serde_json::to_string(&params).expect("write");
    let back: LiveParams = serde_json::from_str(&text).expect("read");
    assert_eq!(back, params);
    assert!(check_version(&back).is_ok());
}

#[test]
pub(super) fn a_wrong_params_version_is_refused() {
    let mut params = CorrectionControl::default().live_params();
    assert_eq!(params.version, LIVE_PARAMS_VERSION);
    params.version += 1;
    assert!(check_version(&params).is_err());
}

#[test]
pub(super) fn app_state_reports_the_correction_control_params() {
    let state = crate::AppState::default();
    // Nobody changed this output, so its sound passes untouched.
    let mut untouched = CorrectionControl::default().live_params();
    untouched.process = false;
    assert_eq!(state.live_params_of("speakers"), untouched);
}
