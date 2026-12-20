//! Wiring tests for the live chain: each drives it through `CorrectionControl`,
//! the control side that publishes EQ, Correction and Check changes. The pure
//! chain tests live with the chain in `nf-live`.

use crate::correction_commands::CorrectionControl;
use crate::test_alloc::assert_no_alloc;
use nf_correction::{ChainHeadroom, CorrectionSettings, CorrectionSource};
use nf_eq::{Channel, FilterKind, GlobalEq, ParametricBand};
use nf_live::{
    chain_latency_samples, limiter_ceiling_gain, reaches_full_scale, LiveChain,
    DEFAULT_LIMITER_CEILING_DBFS,
};
use std::sync::atomic::Ordering;

pub(super) const RATE: u32 = 44_100;

pub(super) fn peak_eq(gain_db: f32) -> GlobalEq {
    let mut eq = GlobalEq::default();
    eq.parametric.enabled = true;
    eq.parametric.bands = vec![ParametricBand {
        enabled: true,
        kind: FilterKind::Peaking,
        frequency_hz: 1_000.0,
        gain_db,
        q: 1.0,
        channel: Channel::Both,
    }];
    eq
}

pub(crate) fn setup(eq: GlobalEq) -> (CorrectionControl, LiveChain) {
    let mut control = CorrectionControl::default();
    control.set_eq(eq);
    let runtime = control.prepare_session(RATE).expect("session");
    let mut chain = LiveChain::new(runtime);
    chain.prepare(f64::from(RATE), 512);
    (control, chain)
}

/// Run one 512-frame block of a 1 kHz sine at 0.1 starting at block
/// `index` (phase continuous across calls) and return its RMS.
pub(super) fn sine_block(chain: &mut LiveChain, index: usize) -> f32 {
    let mut input = vec![0.0_f32; 1024];
    for frame in 0..512 {
        let t = (index * 512 + frame) as f32 / chain.eq().sample_rate();
        let v = 0.1 * (2.0 * std::f32::consts::PI * 1_000.0 * t).sin();
        input[frame * 2] = v;
        input[frame * 2 + 1] = v;
    }
    let mut output = vec![0.0_f32; 1024];
    chain.process(&input, &mut output, 512);
    (output.iter().map(|s| s * s).sum::<f32>() / output.len() as f32).sqrt()
}

/// RMS of the last of `blocks` blocks.
pub(super) fn sine_rms(chain: &mut LiveChain, blocks: usize) -> f32 {
    (0..blocks).map(|i| sine_block(chain, i)).last().unwrap()
}

pub(crate) fn db(ratio: f32) -> f32 {
    20.0 * ratio.log10()
}

mod chain;

pub(super) fn render_step(chain: &mut LiveChain, frame: &mut usize) -> f32 {
    let rate = chain.eq().sample_rate();
    let mut input = vec![0.0_f32; 1_024];
    for index in 0..512 {
        let t = (*frame + index) as f32 / rate;
        let value = 0.2 * (2.0 * std::f32::consts::PI * 1_000.0 * t).sin();
        input[index * 2] = value;
        input[index * 2 + 1] = value;
    }
    *frame += 512;
    let mut output = vec![0.0_f32; 1_024];
    chain.process(&input, &mut output, 512);
    output
        .chunks(2)
        .zip(output.chunks(2).skip(1))
        .map(|(a, b)| (b[0] - a[0]).abs())
        .fold(0.0, f32::max)
}

mod audio_thread;

pub(super) fn chain_with_correction() -> (CorrectionControl, LiveChain) {
    let mut control = CorrectionControl::default();
    control
        .set_settings(CorrectionSettings {
            enabled: true,
            source: CorrectionSource::Room,
            bands: vec![
                ParametricBand {
                    enabled: true,
                    kind: FilterKind::Peaking,
                    frequency_hz: 80.0,
                    gain_db: 4.0,
                    q: 2.0,
                    channel: Channel::Both,
                },
                ParametricBand {
                    enabled: true,
                    kind: FilterKind::Peaking,
                    frequency_hz: 4_000.0,
                    gain_db: -6.0,
                    q: 3.0,
                    channel: Channel::Both,
                },
            ],
            preamp_db: 0.0,
        })
        .expect("correction settings");
    control.set_eq(peak_eq(3.0));
    let runtime = control.prepare_session(RATE).expect("session");
    let mut chain = LiveChain::new(runtime);
    chain.prepare(f64::from(RATE), 512);
    (control, chain)
}

pub(super) fn warm_chain(chain: &mut LiveChain) {
    let warm = vec![0.1_f32; 1024];
    let mut output = vec![0.0_f32; 1024];
    for _ in 0..8 {
        chain.process(&warm, &mut output, 512);
    }
}

mod limiter;

mod clipping;

mod params;
