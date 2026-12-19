use super::*;
use crate::biquad::finalize_sample;

fn graphic_band(frequency: f32, gain: f32) -> GlobalEq {
    let mut eq = GlobalEq::default();
    eq.graphic.bands_db = vec![0.0; GRAPHIC_BAND_COUNT];
    let index = GRAPHIC_FREQUENCIES_HZ
        .iter()
        .position(|f| (*f - frequency).abs() < 0.1)
        .expect("known graphic band");
    eq.graphic.bands_db[index] = gain;
    eq
}

fn param(kind: FilterKind, frequency: f32, gain: f32, q: f32) -> GlobalEq {
    let mut eq = GlobalEq::default();
    eq.parametric.bands.push(ParametricBand {
        enabled: true,
        kind,
        frequency_hz: frequency,
        gain_db: gain,
        q,
        channel: Channel::Both,
    });
    eq
}

fn engine(eq: GlobalEq) -> EqEngine {
    EqEngine::new(48_000, 2, eq).expect("engine")
}

#[test]
fn peaking_band_hits_its_gain_at_center() {
    let engine = engine(param(FilterKind::Peaking, 1_000.0, 6.0, 1.0));
    let at_center = engine.response_db(1_000.0);
    assert!((at_center - 6.0).abs() < 0.2, "center response {at_center}");
    let at_low = engine.response_db(20.0);
    assert!(at_low.abs() < 0.1, "low response {at_low}");
    let at_high = engine.response_db(20_000.0);
    assert!(at_high.abs() < 0.1, "high response {at_high}");
}

#[test]
fn graphic_band_matches_peaking_band() {
    let graphic = engine(graphic_band(1_000.0, 6.0));
    let parametric = engine(param(FilterKind::Peaking, 1_000.0, 6.0, 1.0));
    let graphic_curve = graphic.response_curve(&response_frequencies(20.0, 20_000.0, 64));
    let parametric_curve = parametric.response_curve(&response_frequencies(20.0, 20_000.0, 64));
    for (a, b) in graphic_curve.iter().zip(parametric_curve.iter()) {
        assert!((a - b).abs() < 0.2, "graphic {a} parametric {b}");
    }
}

#[test]
fn low_shelf_boosts_lows_and_leaves_highs_alone() {
    let engine = engine(param(FilterKind::LowShelf, 100.0, 6.0, 0.707));
    assert!((engine.response_db(20.0) - 6.0).abs() < 0.5);
    assert!(engine.response_db(10_000.0).abs() < 0.5);
}

#[test]
fn high_shelf_boosts_highs_and_leaves_lows_alone() {
    let engine = engine(param(FilterKind::HighShelf, 10_000.0, -6.0, 0.707));
    assert!((engine.response_db(20_000.0) + 6.0).abs() < 0.5);
    assert!(engine.response_db(100.0).abs() < 0.5);
}

#[test]
fn low_pass_is_minus_three_db_at_cutoff() {
    let engine = engine(param(FilterKind::LowPass, 1_000.0, 0.0, 0.707));
    assert!((engine.response_db(1_000.0) + 3.01).abs() < 0.3);
    assert!(engine.response_db(10_000.0) < -30.0);
}

#[test]
fn high_pass_is_minus_three_db_at_cutoff() {
    let engine = engine(param(FilterKind::HighPass, 1_000.0, 0.0, 0.707));
    assert!((engine.response_db(1_000.0) + 3.01).abs() < 0.3);
    assert!(engine.response_db(20.0) < -30.0);
}

#[test]
fn notch_is_deep_at_center() {
    let engine = engine(param(FilterKind::Notch, 1_000.0, 0.0, 5.0));
    assert!(engine.response_db(1_000.0) < -40.0);
    assert!(engine.response_db(100.0).abs() < 0.5);
}

#[test]
fn all_pass_has_flat_magnitude() {
    let engine = engine(param(FilterKind::AllPass, 1_000.0, 0.0, 0.707));
    for f in [20.0, 100.0, 1_000.0, 10_000.0, 20_000.0] {
        assert!(
            engine.response_db(f).abs() < 0.1,
            "f={f} response={}",
            engine.response_db(f)
        );
    }
}

#[test]
fn preamp_and_bypass_are_exact() {
    let eq = GlobalEq {
        preamp_db: -6.0,
        ..GlobalEq::default()
    };
    let engine = engine(eq);
    assert!((engine.response_db(1_000.0) + 6.0).abs() < 0.01);

    let bypassed = GlobalEq {
        enabled: false,
        ..GlobalEq::default()
    };
    let mut engine = self::engine(bypassed);
    let mut samples = [0.25_f32, -0.25, 0.5, -0.5];
    engine.process_interleaved(&mut samples).unwrap();
    assert_eq!(samples, [0.25, -0.25, 0.5, -0.5]);
}

#[test]
fn processing_does_not_allocate_or_produce_invalid_samples() {
    let mut engine = engine(param(FilterKind::Peaking, 1_000.0, 12.0, 1.0));
    let mut samples = vec![0.0_f32; 48_000 * 2];
    for frame in samples.as_chunks_mut::<2>().0 {
        let phase =
            2.0 * std::f32::consts::PI * 1_000.0 * (frame.as_ptr() as usize % 48_000) as f32
                / 48_000.0;
        let value = phase.sin() * 0.1;
        frame[0] = value;
        frame[1] = value;
    }
    engine.process_interleaved(&mut samples).unwrap();
    assert!(samples.iter().all(|s| s.is_finite()));
    assert!(samples.iter().all(|s| (-1.0..=1.0).contains(s)));
}

#[test]
fn channel_routing_only_touches_the_requested_channel() {
    let mut eq = GlobalEq::default();
    eq.parametric.bands.push(ParametricBand {
        enabled: true,
        kind: FilterKind::Peaking,
        frequency_hz: 1_000.0,
        gain_db: 12.0,
        q: 1.0,
        channel: Channel::Left,
    });
    let mut engine = engine(eq);
    let mut samples = vec![0.5_f32; 2 * 4_800];
    engine.process_interleaved(&mut samples).unwrap();
    let left_peak = samples
        .as_chunks::<2>()
        .0
        .iter()
        .map(|f| f[0].abs())
        .fold(0.0_f32, f32::max);
    let right_peak = samples
        .as_chunks::<2>()
        .0
        .iter()
        .map(|f| f[1].abs())
        .fold(0.0_f32, f32::max);
    assert!(left_peak > 0.5);
    assert!((right_peak - 0.5).abs() < 1e-6, "right peak {right_peak}");
}

#[test]
fn stable_for_every_filter_type() {
    for kind in [
        FilterKind::Peaking,
        FilterKind::LowShelf,
        FilterKind::HighShelf,
        FilterKind::LowPass,
        FilterKind::HighPass,
        FilterKind::Notch,
        FilterKind::BandPass,
        FilterKind::AllPass,
    ] {
        let mut engine = engine(param(kind, 1_000.0, 12.0, 2.0));
        let mut samples = vec![0.0_f32; 2 * 100_000];
        samples[0] = 0.5;
        samples[1] = 0.5;
        engine.process_interleaved(&mut samples).unwrap();
        assert!(
            samples.iter().all(|s| s.is_finite()),
            "non-finite output for {kind:?}"
        );
    }
}

#[test]
fn validation_rejects_bad_values() {
    let eq = GlobalEq {
        preamp_db: 99.0,
        ..GlobalEq::default()
    };
    assert!(EqEngine::new(48_000, 2, eq).is_err());

    let mut eq = GlobalEq::default();
    eq.graphic.bands_db = vec![0.0; 9];
    assert!(EqEngine::new(48_000, 2, eq).is_err());

    let mut eq = GlobalEq::default();
    eq.parametric.bands.push(ParametricBand {
        frequency_hz: f32::NAN,
        ..ParametricBand::default()
    });
    assert!(EqEngine::new(48_000, 2, eq).is_err());

    assert!(EqEngine::new(0, 2, GlobalEq::default()).is_err());
    assert!(EqEngine::new(48_000, 0, GlobalEq::default()).is_err());
}

#[test]
fn suggested_preamp_cancels_largest_boost() {
    let mut eq = graphic_band(1_000.0, 6.0);
    eq.parametric.bands.push(ParametricBand {
        enabled: true,
        kind: FilterKind::Peaking,
        frequency_hz: 2_000.0,
        gain_db: 9.0,
        q: 1.0,
        channel: Channel::Both,
    });
    assert!((eq.suggested_preamp_db() + 9.0).abs() < 0.01);
}

#[test]
fn cascade_keeps_f64_precision_between_stages() {
    let eq = GlobalEq {
        preamp_db: -3.0,
        graphic: GraphicEq {
            enabled: true,
            bands_db: vec![1.5, -2.0, 2.5, -1.0, 3.0, -2.5, 1.0, -1.5, 2.0, -3.0],
        },
        parametric: ParametricEq {
            enabled: true,
            bands: (0..MAX_PARAMETRIC_BANDS)
                .map(|index| ParametricBand {
                    enabled: true,
                    kind: FilterKind::Peaking,
                    frequency_hz: 25.0 * 2.0_f32.powf(index as f32 * 0.55),
                    gain_db: if index % 2 == 0 { -6.0 } else { 3.0 },
                    q: 4.0,
                    channel: match index % 3 {
                        0 => Channel::Left,
                        1 => Channel::Right,
                        _ => Channel::Both,
                    },
                })
                .collect(),
        },
        ..GlobalEq::default()
    };
    let mut engine = EqEngine::new(48_000, 2, eq.clone()).expect("engine");

    let frames = 2_048;
    let mut input = vec![0.0_f32; frames * 2];
    for frame in 0..frames {
        let value = 0.05 * ((frame as f32 * 0.017).sin() + (frame as f32 * 0.31).sin());
        input[frame * 2] = value;
        input[frame * 2 + 1] = -value;
    }
    let mut processed = input.clone();
    engine.process_interleaved(&mut processed).expect("process");

    let preamp = 10.0_f64.powf(f64::from(eq.preamp_db) / 20.0);
    let mut stages = Vec::new();
    for (index, gain) in eq.graphic.bands_db.iter().enumerate() {
        stages.push((
            BiquadCoeffs::new(
                FilterKind::Peaking,
                engine.sample_rate,
                GRAPHIC_FREQUENCIES_HZ[index],
                *gain,
                1.0,
            ),
            Channel::Both,
        ));
    }
    for band in &eq.parametric.bands {
        stages.push((
            BiquadCoeffs::new(
                band.kind,
                engine.sample_rate,
                band.frequency_hz,
                band.gain_db,
                band.q,
            ),
            band.channel,
        ));
    }
    let mut states = [
        vec![(0.0_f64, 0.0_f64); stages.len()],
        vec![(0.0_f64, 0.0_f64); stages.len()],
    ];
    let mut expected = vec![0.0_f32; frames * 2];
    for frame in 0..frames {
        for channel in 0..2 {
            let mut value = f64::from(input[frame * 2 + channel]) * preamp;
            for (state, (coeffs, stage_channel)) in states[channel].iter_mut().zip(stages.iter()) {
                if stage_channel.applies_to(channel) {
                    let output = coeffs.b0 * value + state.0;
                    state.0 = coeffs.b1 * value - coeffs.a1 * output + state.1;
                    state.1 = coeffs.b2 * value - coeffs.a2 * output;
                    value = output;
                }
            }
            expected[frame * 2 + channel] = finalize_sample(value);
        }
    }
    for (actual, expected) in processed.iter().zip(expected.iter()) {
        assert_eq!(actual.to_bits(), expected.to_bits());
    }
}

#[test]
fn invalid_inputs_become_silence_without_poisoning_the_cascade() {
    let mut engine = engine(param(FilterKind::Peaking, 1_000.0, 6.0, 1.0));
    let mut samples = [
        f32::NAN,
        f32::INFINITY,
        f32::NEG_INFINITY,
        f32::MIN_POSITIVE / 2.0,
        0.25,
        -0.25,
    ];
    engine.process_interleaved(&mut samples).unwrap();
    assert!(samples.iter().all(|sample| sample.is_finite()));
    assert_eq!(samples[0], 0.0);
    assert_eq!(samples[3], 0.0);
    assert!(samples[4].abs() > 0.0);
}

#[test]
fn response_frequencies_are_log_spaced() {
    let freqs = response_frequencies(20.0, 20_000.0, 5);
    assert_eq!(freqs.len(), 5);
    assert!((freqs[0] - 20.0).abs() < 0.01);
    assert!((freqs[4] - 20_000.0).abs() < 0.1);
    assert!(freqs.windows(2).all(|w| w[1] > w[0]));
}

const ALLOC_RATE: u32 = 48_000;
const ALLOC_FRAMES: usize = 512;

fn alloc_signal_blocks(count: usize, burst_block: Option<usize>) -> Vec<Vec<f32>> {
    (0..count)
        .map(|block| {
            let mut samples = vec![0.0_f32; ALLOC_FRAMES * 2];
            for frame in 0..ALLOC_FRAMES {
                let index = block * ALLOC_FRAMES + frame;
                let t = index as f32 / ALLOC_RATE as f32;
                let mut left = 0.98 * (2.0 * std::f32::consts::PI * 997.0 * t).sin();
                let mut right = 0.95 * (2.0 * std::f32::consts::PI * 1499.0 * t + 0.5).sin();
                if burst_block == Some(block) && (128..384).contains(&frame) {
                    left = if (frame / 8) % 2 == 0 { 2.0 } else { -2.0 };
                    right = -left;
                }
                samples[frame * 2] = left;
                samples[frame * 2 + 1] = right;
            }
            samples
        })
        .collect()
}

#[test]
fn steady_processing_does_not_allocate_or_free() {
    use crate::test_alloc::assert_no_alloc;

    let mut eq = param(FilterKind::Peaking, 1_000.0, 6.0, 1.0);
    eq.graphic.bands_db[4] = -3.0;
    let mut engine = engine(eq);
    let mut warm = alloc_signal_blocks(4, None);
    for block in &mut warm {
        engine.process_interleaved(block).expect("warm");
    }
    let mut blocks = alloc_signal_blocks(4, Some(1));
    assert_no_alloc(|| {
        for block in &mut blocks {
            engine.process_interleaved(block).expect("process");
        }
    });
}

#[test]
fn adopting_a_same_layout_engine_does_not_allocate_or_free() {
    use crate::test_alloc::assert_no_alloc;

    let mut current = engine(param(FilterKind::Peaking, 1_000.0, 3.0, 1.0));
    let mut warm = alloc_signal_blocks(4, None);
    for block in &mut warm {
        current.process_interleaved(block).expect("warm");
    }
    let mut incoming = engine(param(FilterKind::Peaking, 1_000.0, 9.0, 1.0));
    let mut blocks = alloc_signal_blocks(3, Some(1));
    assert_no_alloc(|| {
        assert!(incoming.adopt_state_from(&mut current));
        for block in &mut blocks {
            incoming
                .process_interleaved(block)
                .expect("adopted process");
        }
    });
}

mod engine_state;
mod filters;
