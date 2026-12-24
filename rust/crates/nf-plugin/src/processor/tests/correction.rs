use super::*;

#[test]
fn per_channel_correction_bands_are_applied_by_the_correction_stage() {
    let correction = correction_bank(nf_correction::CorrectionSettings {
        enabled: true,
        source: nf_correction::CorrectionSource::Room,
        bands: vec![ParametricBand {
            enabled: true,
            kind: FilterKind::Peaking,
            frequency_hz: 1_000.0,
            gain_db: 6.0,
            q: 1.0,
            channel: Channel::Left,
        }],
        preamp_db: 0.0,
    });
    let mut processor = MonitorProcessor::new(48_000);
    processor.set_banks(BankSet::new(correction, EqBank::flat(48_000)));

    let frames = 2_048;
    let mut left = vec![0.0_f32; frames];
    let mut right = vec![0.0_f32; frames];
    for frame in 0..frames {
        let value = 0.2 * (2.0 * std::f32::consts::PI * 1_000.0 * frame as f32 / 48_000.0).sin();
        left[frame] = value;
        right[frame] = value;
    }
    let pristine_right = right.clone();
    // The automatic headroom preamp applies to both channels even when the
    // band itself is left-only.
    let preamp = processor.correction_bank().preamp_linear();
    process_settled(
        &mut processor,
        &mut left,
        &mut right,
        &MonitorSettings::default(),
    );

    assert!(
        left.iter()
            .zip(right.iter())
            .any(|(l, r)| (l - r).abs() > 0.01),
        "a left-only band must not change the right channel the same way"
    );
    for (actual, expected) in right.iter().zip(pristine_right.iter()) {
        assert!(
            (actual - expected * preamp).abs() < 1e-6,
            "the right channel should only receive the shared preamp"
        );
    }
}

#[test]
fn flat_correction_is_unity() {
    let mut processor = processor_with(&GlobalEq::default());
    let mut left = vec![0.123, -0.5, 0.999, -1.0, 1.0e-12];
    let mut right = vec![-0.123, 0.5, -0.999, 1.0, -1.0e-12];
    let expected_left = left.clone();
    let expected_right = right.clone();

    process_settled(
        &mut processor,
        &mut left,
        &mut right,
        &MonitorSettings::default(),
    );

    for (actual, expected) in left.iter().zip(expected_left.iter()) {
        assert!(
            (actual - expected).abs() <= 1e-6,
            "flat correction changed {expected} to {actual}"
        );
    }
    for (actual, expected) in right.iter().zip(expected_right.iter()) {
        assert!(
            (actual - expected).abs() <= 1e-6,
            "flat correction changed {expected} to {actual}"
        );
    }
}

#[test]
fn reported_latency_follows_the_active_bank_delay() {
    let rate = 48_000;
    let mut processor = MonitorProcessor::new(rate);
    assert_eq!(processor.latency_samples(), 0);
    let delayed = CorrectionCoreBank::flat(rate)
        .with_channel_delay_ms([1.0, 0.0])
        .expect("valid delay");
    assert_eq!(
        delayed.latency_samples(),
        nf_correction::FRACTIONAL_DELAY_LATENCY_SAMPLES
    );
    processor.set_banks(BankSet::new(delayed, EqBank::flat(rate)));
    assert_eq!(
        processor.latency_samples(),
        nf_correction::FRACTIONAL_DELAY_LATENCY_SAMPLES as u32
    );
    processor.set_banks(BankSet::flat(rate));
    assert_eq!(processor.latency_samples(), 0);
}

#[test]
fn reported_latency_does_not_wait_for_a_running_fade() {
    let rate = 48_000;
    let mut processor = MonitorProcessor::new(rate);
    let mut left = [0.1_f32; 64];
    let mut right = left;
    // The second change starts a 10 ms fade that this short block leaves open.
    for _ in 0..2 {
        processor.set_banks(BankSet::flat(rate));
        processor.process_block(&mut left, &mut right, &MonitorSettings::default());
    }
    let delayed = CorrectionCoreBank::flat(rate)
        .with_channel_delay_ms([1.0, 0.0])
        .expect("valid delay");
    processor.set_banks(BankSet::new(delayed, EqBank::flat(rate)));
    assert_eq!(
        processor.latency_samples(),
        nf_correction::FRACTIONAL_DELAY_LATENCY_SAMPLES as u32
    );
}

#[test]
fn trim_applies_exact_gain() {
    for trim_db in [-24.0_f32, -6.0, 0.0, 3.5, 12.0] {
        let mut processor = processor_with(&GlobalEq::default());
        let input = 0.25_f32;
        let mut left = vec![input; 8];
        let mut right = vec![-input; 8];
        let expected = input * 10.0_f32.powf(trim_db / 20.0);
        let settings = MonitorSettings {
            output_trim_db: trim_db,
            ..MonitorSettings::default()
        };

        process_settled(&mut processor, &mut left, &mut right, &settings);

        assert!(
            left.iter().all(|sample| (sample - expected).abs() <= 1e-6),
            "trim {trim_db} dB: expected {expected}, got {:?}",
            left[0]
        );
        assert!(right.iter().all(|sample| (sample + expected).abs() <= 1e-6));
    }
}

#[test]
fn mono_sums_correctly() {
    let mut processor = processor_with(&GlobalEq::default());
    let left_in = [0.2_f32, -0.4, 1.0];
    let right_in = [0.4_f32, 0.2, -1.0];
    for (l, r) in left_in.iter().zip(right_in.iter()) {
        let mut left = [*l];
        let mut right = [*r];
        let settings = MonitorSettings {
            mono: true,
            ..MonitorSettings::default()
        };
        process_settled(&mut processor, &mut left, &mut right, &settings);
        let expected = 0.5 * (*l + *r);
        assert!((left[0] - expected).abs() <= 1e-6);
        assert!((right[0] - expected).abs() <= 1e-6);
        assert_eq!(left[0], right[0]);
    }
}

#[test]
fn nan_and_infinite_inputs_become_silence_without_poisoning_state() {
    let mut processor = processor_with(&peaking(1_000.0, 6.0));
    let mut left = vec![
        f32::NAN,
        f32::INFINITY,
        f32::NEG_INFINITY,
        f32::MIN_POSITIVE / 2.0,
    ];
    let mut right = left.clone();

    processor.process_block(&mut left, &mut right, &MonitorSettings::default());

    assert!(left.iter().all(|sample| *sample == 0.0));
    assert!(right.iter().all(|sample| *sample == 0.0));

    let mut left = vec![0.25_f32; 32];
    let mut right = vec![-0.25_f32; 32];
    processor.process_block(&mut left, &mut right, &MonitorSettings::default());
    assert!(left.iter().all(|sample| sample.is_finite()));
    assert!(right.iter().all(|sample| sample.is_finite()));
    assert!(
        left.iter().any(|sample| *sample != 0.0),
        "finite input after a NaN block should still be processed"
    );
}

#[test]
fn sample_rate_change_rebuilds_coefficients() {
    let eq = peaking(1_000.0, 6.0);
    let at_48k = EqBank::from_settings(48_000, &eq).expect("48 kHz bank");
    let at_96k = EqBank::from_settings(96_000, &eq).expect("96 kHz bank");

    assert_eq!(at_48k.stage_count(), 1);
    assert_eq!(at_96k.stage_count(), 1);
    assert_ne!(
        at_48k.stage(0).expect("stage").coeffs,
        at_96k.stage(0).expect("stage").coeffs,
        "RBJ coefficients must be rebuilt for the new sample rate"
    );

    let mut processor_48k = processor_with(&eq);
    let mut left_48k = [0.5_f32; 32];
    let mut right_48k = [0.5_f32; 32];
    process_settled(
        &mut processor_48k,
        &mut left_48k,
        &mut right_48k,
        &MonitorSettings::default(),
    );

    let mut processor_96k = MonitorProcessor::new(96_000);
    processor_96k
        .set_sample_rate(96_000, &eq)
        .expect("96 kHz rebuild");
    assert_eq!(processor_96k.sample_rate(), 96_000);
    let mut left_96k = [0.5_f32; 32];
    let mut right_96k = [0.5_f32; 32];
    process_settled(
        &mut processor_96k,
        &mut left_96k,
        &mut right_96k,
        &MonitorSettings::default(),
    );

    assert_eq!(processor_96k.eq_bank().sample_rate(), 96_000);
    assert_ne!(
        bits(&left_48k),
        bits(&left_96k),
        "processing should use the rebuilt coefficients"
    );
}

#[test]
fn solo_mutes_the_other_channel() {
    let mut processor = processor_with(&GlobalEq::default());
    let mut left = [0.25_f32];
    let mut right = [0.5_f32];
    process_settled(
        &mut processor,
        &mut left,
        &mut right,
        &MonitorSettings {
            solo: SoloMode::Left,
            ..MonitorSettings::default()
        },
    );
    assert!((left[0] - 0.25).abs() <= 1e-6);
    assert_eq!(right[0], 0.0);

    // A fresh processor, because a change of solo ramps.
    let mut processor = processor_with(&GlobalEq::default());
    let mut left = [0.25_f32];
    let mut right = [0.5_f32];
    process_settled(
        &mut processor,
        &mut left,
        &mut right,
        &MonitorSettings {
            solo: SoloMode::Right,
            ..MonitorSettings::default()
        },
    );
    assert_eq!(left[0], 0.0);
    assert!((right[0] - 0.5).abs() <= 1e-6);
}

#[test]
fn dry_wet_blends_without_clicks_in_the_static_case() {
    let mut processor = processor_with(&peaking(1_000.0, 12.0));
    let mut left = [0.2_f32; 64];
    let mut right = [0.2_f32; 64];
    process_settled(
        &mut processor,
        &mut left,
        &mut right,
        &MonitorSettings {
            dry_wet: 0.0,
            ..MonitorSettings::default()
        },
    );
    // The input at the level of the corrected side, whose headroom cancels the
    // 12 dB boost, and nothing else.
    let expected = 0.2 * 10.0_f32.powf(-12.0 / 20.0);
    assert!(left.iter().all(|sample| (*sample - expected).abs() <= 1e-4));

    let mut processor = processor_with(&peaking(1_000.0, 12.0));
    let mut left = [0.2_f32; 64];
    let mut right = [0.2_f32; 64];
    process_settled(
        &mut processor,
        &mut left,
        &mut right,
        &MonitorSettings::default(),
    );
    assert!(
        left.iter().any(|sample| (*sample - expected).abs() > 1e-2),
        "fully wet should apply the correction"
    );
}

#[test]
fn matches_the_nf_eq_engine_for_a_reference_chain() {
    // This is the integration check for "the plugin uses nf-eq": the same
    // GlobalEq, stage order and RBJ coefficients must produce the same
    // samples as EqEngine. The plugin keeps its own state only to support
    // audio-thread reset and denormal flushing.
    let mut eq = GlobalEq {
        preamp_db: -2.0,
        ..GlobalEq::default()
    };
    eq.graphic.bands_db[4] = 3.5;
    eq.parametric.bands.push(ParametricBand {
        enabled: true,
        kind: FilterKind::LowShelf,
        frequency_hz: 120.0,
        gain_db: 4.0,
        q: 0.707,
        channel: Channel::Both,
    });
    eq.parametric.bands.push(ParametricBand {
        enabled: true,
        kind: FilterKind::Peaking,
        frequency_hz: 3_200.0,
        gain_db: -5.0,
        q: 1.4,
        channel: Channel::Left,
    });

    let frames = 2_048;
    let mut left = vec![0.0_f32; frames];
    let mut right = vec![0.0_f32; frames];
    for frame in 0..frames {
        let phase = 2.0 * std::f32::consts::PI * 997.0 * frame as f32 / 48_000.0;
        left[frame] = 0.08 * phase.sin();
        right[frame] = 0.08 * (phase * 1.37).sin();
    }

    // EqEngine has no automatic headroom, so this comparison runs with it off.
    let mut ours = MonitorProcessor::new(48_000);
    ours.set_banks(
        BankSet::new(
            CorrectionCoreBank::flat(48_000),
            EqBank::from_settings(48_000, &eq).expect("EQ bank"),
        )
        .with_auto_headroom(false),
    );
    let mut ours_left = left.clone();
    let mut ours_right = right.clone();
    process_settled(
        &mut ours,
        &mut ours_left,
        &mut ours_right,
        &MonitorSettings::default(),
    );

    let mut interleaved = Vec::with_capacity(frames * 2);
    for frame in 0..frames {
        interleaved.push(left[frame]);
        interleaved.push(right[frame]);
    }
    let mut engine = nf_eq::EqEngine::new(48_000, 2, eq).expect("reference engine");
    engine
        .process_interleaved(&mut interleaved)
        .expect("reference processing");

    for frame in 0..frames {
        let expected_left = interleaved[frame * 2];
        let expected_right = interleaved[frame * 2 + 1];
        assert!(
            (ours_left[frame] - expected_left).abs() <= 1e-6,
            "left frame {frame}: {} vs {expected_left}",
            ours_left[frame]
        );
        assert!(
            (ours_right[frame] - expected_right).abs() <= 1e-6,
            "right frame {frame}: {} vs {expected_right}",
            ours_right[frame]
        );
    }
}
