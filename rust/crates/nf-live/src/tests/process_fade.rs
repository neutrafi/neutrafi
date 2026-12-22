//! The process switch: a 10 ms linear crossfade between the dry input and the
//! chain, and a memory reset before the chain resumes.

use crate::test_alloc::assert_no_alloc;
use crate::{
    build_live_chain, LiveChain, LiveChainPublisher, LiveParams, Route, LIVE_PARAMS_VERSION,
};
use nf_correction::CorrectionSettings;
use nf_eq::{Channel, FilterKind, GlobalEq, ParametricBand};
use std::sync::atomic::Ordering;

pub(super) const RATE: u32 = 48_000;
pub(super) const BLOCK: usize = 256;

pub(super) fn params(process: bool) -> LiveParams {
    let mut eq = GlobalEq::default();
    eq.parametric.enabled = true;
    eq.parametric.bands = vec![ParametricBand {
        enabled: true,
        kind: FilterKind::Peaking,
        frequency_hz: 1_000.0,
        gain_db: 6.0,
        q: 1.0,
        channel: Channel::Both,
    }];
    LiveParams {
        version: LIVE_PARAMS_VERSION,
        process,
        correction: CorrectionSettings::default(),
        night: None,
        channel_delay_ms: [0.0; 2],
        bypassed: false,
        compare: false,
        auto_headroom: true,
        target: Vec::new(),
        eq,
        compare_offset_db: 0.0,
        check: None,
        limiter_ceiling_dbfs: -0.3,
        route: Route::default(),
    }
}

pub(super) fn prepared(params: &LiveParams) -> (LiveChain, LiveChainPublisher) {
    let (mut chain, publisher) = build_live_chain(params, RATE).expect("chain");
    chain.prepare(f64::from(RATE), BLOCK);
    (chain, publisher)
}

/// Deterministic interleaved stereo noise in -0.5..0.5, `frames` long.
pub(super) fn noise(frames: usize, seed: u32) -> Vec<f32> {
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

/// Process `input` in blocks, as the audio thread does. Every block runs
/// without allocating.
pub(super) fn run(chain: &mut LiveChain, input: &[f32]) -> Vec<f32> {
    let mut output = vec![0.0_f32; input.len()];
    for (src, dst) in input.chunks(BLOCK * 2).zip(output.chunks_mut(BLOCK * 2)) {
        assert_no_alloc(|| chain.process(src, dst, src.len() / 2));
    }
    output
}

pub(super) fn bits(samples: &[f32]) -> Vec<u32> {
    samples.iter().map(|sample| sample.to_bits()).collect()
}

#[test]
pub(super) fn off_from_the_start_passes_the_input_through_bit_for_bit() {
    let (mut chain, _) = prepared(&params(false));
    let input = noise(RATE as usize / 10, 1);
    assert_eq!(bits(&run(&mut chain, &input)), bits(&input));
}

#[test]
pub(super) fn fade_out_steps_stay_within_the_ramp_and_end_dry() {
    let (mut chain, _) = prepared(&params(true));
    let flag = chain.process_flag();
    let dry = 0.5_f32;
    let wet = run(&mut chain, &vec![dry; RATE as usize / 4 * 2])
        .last()
        .copied()
        .expect("sample");
    assert!((wet - dry).abs() > 0.1, "wet {wet} must differ from dry");

    flag.store(false, Ordering::Relaxed);
    let out = run(&mut chain, &vec![dry; RATE as usize / 20 * 2]);
    let fade = RATE as usize / 100;
    // Each frame moves the mix by 1 / fade, so a sample steps by at most
    // |wet - dry| / fade. Allow 1 % for float rounding.
    let max_step = (wet - dry).abs() / fade as f32 * 1.01 + 1e-6;
    let mut previous = wet;
    for frame in 0..fade {
        let value = out[frame * 2];
        assert!((value - previous).abs() <= max_step, "frame {frame}");
        previous = value;
    }
    assert!(out[fade * 2..].iter().all(|sample| *sample == dry));
}

#[test]
pub(super) fn resuming_matches_a_fresh_chain_once_faded_in() {
    let (mut chain, _) = prepared(&params(true));
    let flag = chain.process_flag();
    run(&mut chain, &noise(RATE as usize / 5, 1));
    flag.store(false, Ordering::Relaxed);
    run(&mut chain, &noise(RATE as usize / 10, 2));

    flag.store(true, Ordering::Relaxed);
    let (mut fresh, _) = prepared(&params(true));
    let tail = noise(RATE as usize / 5, 3);
    let resumed = run(&mut chain, &tail);
    let reference = run(&mut fresh, &tail);
    // The fade-in lasts 10 ms; from its end the resumed chain is a fresh one.
    let settled = RATE as usize / 100 * 2;
    assert!(bits(&resumed[settled..]) == bits(&reference[settled..]));
}
