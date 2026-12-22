//! Engine stage layout, bypass paths, buffer checks and clip counting.

use super::*;

#[test]
fn engine_reports_its_configuration() {
    let eq = param(FilterKind::Peaking, 1_000.0, 3.0, 1.0);
    let mut engine = EqEngine::new(96_000, 2, eq.clone()).unwrap();
    assert_eq!(engine.sample_rate(), 96_000.0);
    assert_eq!(engine.channels(), 2);
    assert_eq!(engine.settings(), &eq);
    assert_eq!(engine.stage_count(), 1);
    assert_eq!(engine.clipped_samples(), 0);

    let flat = GlobalEq::default();
    engine.set_settings(flat.clone()).unwrap();
    assert_eq!(engine.stage_count(), 0);
    assert_eq!(engine.settings(), &flat);
}

#[test]
fn set_settings_keeps_previous_settings_on_error() {
    let mut engine = engine(param(FilterKind::Peaking, 1_000.0, 3.0, 1.0));
    let before = engine.settings().clone();
    let bad = GlobalEq {
        preamp_db: 40.0,
        ..GlobalEq::default()
    };
    assert_eq!(engine.set_settings(bad), Err(EqError::InvalidPreamp(40.0)));
    assert_eq!(engine.settings(), &before);
    assert_eq!(engine.stage_count(), 1);
}

#[test]
fn stage_layout_skips_disabled_and_zero_gain_bands() {
    let table: [(&str, GlobalEq, usize); 6] = [
        ("zero graphic bands", GlobalEq::default(), 0),
        ("non-zero graphic band", graphic_band(1_000.0, 2.0), 1),
        (
            "zero-gain peak skipped",
            param(FilterKind::Peaking, 1_000.0, 0.0, 1.0),
            0,
        ),
        (
            "zero-gain shelf skipped",
            param(FilterKind::LowShelf, 100.0, 0.0, 0.7),
            0,
        ),
        (
            "zero-gain notch kept",
            param(FilterKind::Notch, 1_000.0, 0.0, 1.0),
            1,
        ),
        (
            "disabled band skipped",
            {
                let mut eq = param(FilterKind::LowPass, 5_000.0, 0.0, 0.7);
                eq.parametric.bands[0].enabled = false;
                eq
            },
            0,
        ),
    ];
    for (label, eq, stages) in table {
        let engine = EqEngine::new(48_000, 2, eq).unwrap();
        assert_eq!(engine.stage_count(), stages, "{label}");
    }

    let mut disabled_section = param(FilterKind::LowPass, 5_000.0, 0.0, 0.7);
    disabled_section.parametric.enabled = false;
    disabled_section.graphic.bands_db[5] = 3.0;
    disabled_section.enabled = true;
    let engine = EqEngine::new(48_000, 2, disabled_section).unwrap();
    assert_eq!(engine.stage_count(), 1, "graphic still applies");
}

#[test]
fn disabled_engine_reports_flat_response() {
    let eq = GlobalEq {
        enabled: false,
        preamp_db: -9.0,
        ..param(FilterKind::Peaking, 1_000.0, 12.0, 1.0)
    };
    let engine = engine(eq);
    assert_eq!(engine.response_db(1_000.0), 0.0);
    assert_eq!(engine.channel_response_db(0, 1_000.0), 0.0);
    assert_eq!(engine.channel_response_db(1, 50.0), 0.0);
}

#[test]
fn channel_response_only_counts_stages_for_that_channel() {
    let mut eq = GlobalEq {
        preamp_db: -6.0,
        ..GlobalEq::default()
    };
    eq.parametric.bands.push(ParametricBand {
        kind: FilterKind::Peaking,
        frequency_hz: 1_000.0,
        gain_db: 6.0,
        q: 1.0,
        channel: Channel::Left,
        enabled: true,
    });
    let engine = engine(eq);
    let left = engine.channel_response_db(0, 1_000.0);
    let right = engine.channel_response_db(1, 1_000.0);
    assert!((left - 0.0).abs() < 0.05, "left {left}");
    assert!((right + 6.0).abs() < 0.05, "right {right}");
    assert!((engine.response_db(1_000.0) - left).abs() < 0.05);
}

#[test]
fn preamp_only_processing_scales_samples_without_stages() {
    let eq = GlobalEq {
        preamp_db: -6.0,
        ..GlobalEq::default()
    };
    let mut engine = engine(eq);
    let mut samples = [0.5_f32, -0.5, 1.0, -1.0];
    engine.process_interleaved(&mut samples).unwrap();
    let scale = 10.0_f32.powf(-6.0 / 20.0);
    for (out, input) in samples.iter().zip([0.5_f32, -0.5, 1.0, -1.0]) {
        assert!((out - input * scale).abs() < 1e-6, "{out} vs {input}");
    }
}

#[test]
fn preamp_only_boost_is_clipped_and_counted() {
    let eq = GlobalEq {
        preamp_db: 6.0,
        ..GlobalEq::default()
    };
    let mut engine = engine(eq);
    let mut samples = [0.8_f32, -0.8, 1.0, -1.0];
    engine.process_interleaved(&mut samples).unwrap();
    assert_eq!(samples, [1.0, -1.0, 1.0, -1.0]);
    assert_eq!(engine.clipped_samples(), 4);
}

#[test]
fn preamp_only_sanitizes_non_finite_inputs_and_unity_stays_bit_exact() {
    let mut boosted = engine(GlobalEq {
        preamp_db: -6.0,
        ..GlobalEq::default()
    });
    let mut samples = [f32::NAN, f32::INFINITY, f32::NEG_INFINITY, 1e-40];
    boosted.process_interleaved(&mut samples).unwrap();
    assert_eq!(samples, [0.0, 0.0, 0.0, 0.0]);
    assert_eq!(boosted.clipped_samples(), 0);

    let mut unity = engine(GlobalEq::default());
    let mut exact = [f32::NAN, 1.5, -2.0, 0.25];
    let before = exact;
    unity.process_interleaved(&mut exact).unwrap();
    assert_eq!(exact.map(f32::to_bits), before.map(f32::to_bits));
    assert_eq!(unity.clipped_samples(), 0);
}

#[test]
fn buffer_length_must_match_channel_count() {
    let mut engine = engine(GlobalEq::default());
    let mut odd = [0.1_f32, 0.2, 0.3];
    assert_eq!(
        engine.process_interleaved(&mut odd),
        Err(EqError::InvalidBufferLength {
            len: 3,
            channels: 2
        })
    );
    assert_eq!(odd, [0.1, 0.2, 0.3], "samples must be untouched on error");
    let mut empty: [f32; 0] = [];
    assert!(engine.process_interleaved(&mut empty).is_ok());
}

#[test]
fn non_finite_inputs_become_silence_and_overs_are_counted() {
    let mut engine = engine(param(FilterKind::Peaking, 1_000.0, 12.0, 1.0));
    let mut samples = [f32::NAN, f32::INFINITY, 0.0, 0.0];
    engine.process_interleaved(&mut samples).unwrap();
    assert!(samples.iter().all(|s| s.is_finite()));
    assert_eq!(&samples[0..2], &[0.0, 0.0]);

    let mut loud: Vec<f32> = (0..512)
        .map(|n| 0.9 * (2.0 * std::f32::consts::PI * 1_000.0 * n as f32 / 48_000.0).sin())
        .collect();
    engine.process_interleaved(&mut loud).unwrap();
    assert!(engine.clipped_samples() > 0);
    assert!(loud.iter().all(|s| s.abs() <= 1.0));
}

#[test]
fn a_target_plays_ahead_of_the_eq_and_without_it() {
    let shelf = ParametricBand {
        kind: FilterKind::LowShelf,
        frequency_hz: 105.0,
        gain_db: 6.0,
        q: 0.707,
        ..ParametricBand::default()
    };
    let eq = param(FilterKind::Peaking, 1_000.0, -4.0, 1.0);
    let both = EqEngine::with_target(48_000, 2, eq.clone(), vec![shelf.clone()]).unwrap();
    assert_eq!(both.stage_count(), 2);
    assert!((both.response_db(20.0) - 6.0).abs() < 0.3);
    assert!((both.response_db(1_000.0) + 4.0).abs() < 0.3);

    // The EQ's own switch does not reach the target.
    let off = GlobalEq {
        enabled: false,
        ..eq
    };
    let mut alone = EqEngine::with_target(48_000, 2, off, vec![shelf]).unwrap();
    assert_eq!(alone.stage_count(), 1);
    assert!(!alone.is_transparent());
    assert!((alone.channel_response_db(0, 20.0) - 6.0).abs() < 0.3);
    assert!(alone.response_db(1_000.0).abs() < 0.3);

    // Both survive a change of rate and of the EQ.
    let resampled = both.at_rate(96_000).unwrap();
    assert_eq!(resampled.sample_rate(), 96_000.0);
    assert_eq!(resampled.stage_count(), 2);
    alone.set_settings(GlobalEq::default()).unwrap();
    assert_eq!(alone.stage_count(), 1);
}

#[test]
fn a_target_outside_the_limits_is_refused() {
    let bad = ParametricBand {
        gain_db: 90.0,
        ..ParametricBand::default()
    };
    assert!(EqEngine::with_target(48_000, 2, GlobalEq::default(), vec![bad]).is_err());
}
