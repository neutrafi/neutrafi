use super::*;

#[test]
fn eq_layout_change_crossfades_without_a_step() {
    let rate = 48_000;
    let correction = CorrectionCoreBank::flat(rate);
    let mut processor = MonitorProcessor::new(rate);
    processor.set_banks(BankSet::new(correction, EqBank::flat(rate), false));
    let mut frame = 0;
    for _ in 0..10 {
        render_processor_step(&mut processor, &mut frame);
    }
    let before = render_processor_step(&mut processor, &mut frame);

    let mut eq = GlobalEq {
        preamp_db: 0.0,
        ..GlobalEq::default()
    };
    eq.parametric.bands = vec![
        ParametricBand {
            enabled: true,
            kind: FilterKind::Peaking,
            frequency_hz: 120.0,
            gain_db: 6.0,
            q: 1.0,
            channel: Channel::Both,
        },
        ParametricBand {
            enabled: true,
            kind: FilterKind::Peaking,
            frequency_hz: 5_000.0,
            gain_db: -6.0,
            q: 3.0,
            channel: Channel::Right,
        },
    ];
    let eq = EqBank::from_settings(rate, &eq).expect("EQ bank");
    processor.set_banks(BankSet::new(correction, eq, false));
    let mut transition = 0.0_f32;
    for _ in 0..3 {
        transition = transition.max(render_processor_step(&mut processor, &mut frame));
    }
    for _ in 0..10 {
        render_processor_step(&mut processor, &mut frame);
    }
    let after = render_processor_step(&mut processor, &mut frame);
    let normal = before.max(after);
    assert!(
        transition <= normal * 1.1 + 1.0e-5,
        "EQ layout change stepped {transition}, normal step {normal}"
    );
}

#[test]
fn stored_correction_bypass_is_bit_exact() {
    // Legacy stored documents contain the whole chain. Their Correction
    // switch keeps the original pass-through behaviour so old sessions are
    // unchanged.
    let mut processor = MonitorProcessor::new(48_000);
    processor.set_banks(BankSet::new(
        CorrectionCoreBank::flat(48_000),
        EqBank::from_settings(48_000, &peaking(1_000.0, 6.0)).expect("EQ bank"),
        true,
    ));
    let mut left = vec![0.1, -0.25, 0.5, -0.75, 1.0e-20];
    let mut right = vec![-0.1, 0.25, -0.5, 0.75, -3.0];
    let original_left = bits(&left);
    let original_right = bits(&right);
    let settings = MonitorSettings {
        bypass: true,
        ..MonitorSettings::default()
    };

    processor.process_block(&mut left, &mut right, &settings);

    assert_eq!(bits(&left), original_left);
    assert_eq!(bits(&right), original_right);
}

#[test]
fn legacy_bypass_meter_shows_the_peak_and_leaves_audio_bit_exact() {
    use crate::test_alloc::assert_no_alloc;

    for settings in [
        MonitorSettings {
            bypass: true,
            ..MonitorSettings::default()
        },
        MonitorSettings {
            correction_enabled: false,
            ..MonitorSettings::default()
        },
    ] {
        let mut processor = MonitorProcessor::new(48_000);
        processor.set_banks(BankSet::new(
            CorrectionCoreBank::flat(48_000),
            EqBank::from_settings(48_000, &peaking(1_000.0, 6.0)).expect("EQ bank"),
            true,
        ));
        let mut left = vec![0.1, -0.25, 0.5, -0.75, 1.0e-20];
        let mut right = vec![-0.1, 0.25, -0.5, 0.75, -3.0];
        let original_left = bits(&left);
        let original_right = bits(&right);

        assert_no_alloc(|| processor.process_block(&mut left, &mut right, &settings));

        assert_eq!(bits(&left), original_left);
        assert_eq!(bits(&right), original_right);
        let (peak_l, peak_r) = processor.meter().peaks();
        assert_eq!(peak_l, 0.75);
        assert_eq!(peak_r, 3.0);
        assert!(peak_l > 0.0 && peak_r > 0.0);
    }
}

#[test]
fn legacy_correction_toggle_crossfades_without_a_step() {
    use crate::test_alloc::assert_no_alloc;

    const BLOCK: usize = 256;
    let active = MonitorSettings::default();
    let off_variants = [
        MonitorSettings {
            correction_enabled: false,
            ..MonitorSettings::default()
        },
        MonitorSettings {
            bypass: true,
            ..MonitorSettings::default()
        },
    ];

    for sample_rate in [44_100_u32, 48_000] {
        for off in off_variants {
            let mut processor = MonitorProcessor::new(sample_rate);
            processor.set_banks(legacy_correction_bank(sample_rate));
            let mut left = vec![0.0_f32; BLOCK];
            let mut right = vec![0.0_f32; BLOCK];
            let mut frame = 0_usize;

            // Warm the active filters, then measure the ordinary active
            // signal's largest sample-to-sample step.
            assert_no_alloc(|| {
                for _ in 0..12 {
                    fill_monitor_sine(&mut left, &mut right, sample_rate, frame);
                    frame += BLOCK;
                    processor.process_block(&mut left, &mut right, &active);
                }
            });
            let mut previous = left[BLOCK - 1];
            let mut normal_step = 0.0_f32;
            assert_no_alloc(|| {
                fill_monitor_sine(&mut left, &mut right, sample_rate, frame);
                frame += BLOCK;
                processor.process_block(&mut left, &mut right, &active);
                for sample in &left {
                    normal_step = normal_step.max((sample - previous).abs());
                    previous = *sample;
                }
            });

            let mut worst_off = 0.0_f32;
            assert_no_alloc(|| {
                for _ in 0..4 {
                    fill_monitor_sine(&mut left, &mut right, sample_rate, frame);
                    frame += BLOCK;
                    processor.process_block(&mut left, &mut right, &off);
                    for sample in &left {
                        worst_off = worst_off.max((sample - previous).abs());
                        previous = *sample;
                    }
                }
            });

            let mut worst_on = 0.0_f32;
            assert_no_alloc(|| {
                for _ in 0..4 {
                    fill_monitor_sine(&mut left, &mut right, sample_rate, frame);
                    frame += BLOCK;
                    processor.process_block(&mut left, &mut right, &active);
                    for sample in &left {
                        worst_on = worst_on.max((sample - previous).abs());
                        previous = *sample;
                    }
                }
            });

            let limit = normal_step * 1.1 + 1.0e-4;
            assert!(
                worst_off <= limit,
                "{sample_rate} Hz, off={off:?}: switching off stepped {worst_off}, normal {normal_step}"
            );
            assert!(
                worst_on <= limit,
                "{sample_rate} Hz, off={off:?}: switching on stepped {worst_on}, normal {normal_step}"
            );
        }
    }
}

#[test]
fn legacy_correction_fade_off_returns_to_bit_exact_input() {
    use crate::test_alloc::assert_no_alloc;

    const BLOCK: usize = 256;
    for sample_rate in [44_100_u32, 48_000] {
        for off in [
            MonitorSettings {
                correction_enabled: false,
                ..MonitorSettings::default()
            },
            MonitorSettings {
                bypass: true,
                ..MonitorSettings::default()
            },
        ] {
            let mut processor = MonitorProcessor::new(sample_rate);
            processor.set_banks(legacy_correction_bank(sample_rate));
            let mut left = vec![0.0_f32; BLOCK];
            let mut right = vec![0.0_f32; BLOCK];
            let mut frame = 0_usize;
            assert_no_alloc(|| {
                for _ in 0..8 {
                    fill_monitor_sine(&mut left, &mut right, sample_rate, frame);
                    frame += BLOCK;
                    processor.process_block(&mut left, &mut right, &MonitorSettings::default());
                }
                let fade_samples =
                    (sample_rate as f32 * nf_correction::BYPASS_CROSSFADE_MS / 1_000.0) as usize;
                let blocks = fade_samples.div_ceil(BLOCK) + 1;
                for _ in 0..blocks {
                    fill_monitor_sine(&mut left, &mut right, sample_rate, frame);
                    frame += BLOCK;
                    processor.process_block(&mut left, &mut right, &off);
                }
            });

            // New arbitrary input after the fade has settled must pass
            // through untouched, byte for byte.
            for (index, sample) in left.iter_mut().enumerate() {
                *sample = if index % 2 == 0 { 0.375 } else { -0.625 };
                right[index] = if index % 3 == 0 { -0.25 } else { 0.125 };
            }
            let expected_left = left.clone();
            let expected_right = right.clone();
            assert_no_alloc(|| {
                processor.process_block(&mut left, &mut right, &off);
            });
            assert_eq!(bits(&left), bits(&expected_left));
            assert_eq!(bits(&right), bits(&expected_right));
            let (peak_l, peak_r) = processor.meter().peaks();
            assert!((peak_l - 0.625).abs() < 1.0e-6);
            assert!((peak_r - 0.25).abs() < 1.0e-6);
        }
    }
}

#[test]
fn legacy_correction_fade_on_matches_never_toggled_reference() {
    use crate::test_alloc::assert_no_alloc;

    const BLOCK: usize = 256;
    let active = MonitorSettings::default();
    let off = MonitorSettings {
        correction_enabled: false,
        ..MonitorSettings::default()
    };
    for sample_rate in [44_100_u32, 48_000] {
        let banks = legacy_correction_bank(sample_rate);
        let mut toggled = MonitorProcessor::new(sample_rate);
        toggled.set_banks(banks);
        let mut reference = MonitorProcessor::new(sample_rate);
        reference.set_banks(banks);
        let mut toggled_left = vec![0.0_f32; BLOCK];
        let mut toggled_right = vec![0.0_f32; BLOCK];
        let mut reference_left = vec![0.0_f32; BLOCK];
        let mut reference_right = vec![0.0_f32; BLOCK];
        let mut frame = 0_usize;
        let mut on_samples = 0_usize;
        let mut max_after_fade = 0.0_f32;

        assert_no_alloc(|| {
            // Let both processors settle in the active state.
            for _ in 0..12 {
                fill_monitor_sine(&mut toggled_left, &mut toggled_right, sample_rate, frame);
                fill_monitor_sine(
                    &mut reference_left,
                    &mut reference_right,
                    sample_rate,
                    frame,
                );
                frame += BLOCK;
                toggled.process_block(&mut toggled_left, &mut toggled_right, &active);
                reference.process_block(&mut reference_left, &mut reference_right, &active);
            }
            // Switch off for long enough to finish the fade and skip
            // processing for several blocks.
            for _ in 0..8 {
                fill_monitor_sine(&mut toggled_left, &mut toggled_right, sample_rate, frame);
                fill_monitor_sine(
                    &mut reference_left,
                    &mut reference_right,
                    sample_rate,
                    frame,
                );
                frame += BLOCK;
                toggled.process_block(&mut toggled_left, &mut toggled_right, &off);
                reference.process_block(&mut reference_left, &mut reference_right, &active);
            }
            // Switch on again. The filter state was reset on re-entry, so
            // its history differs from the never-toggled reference; after
            // the 10 ms fade the residual state transient is below 1e-6.
            let fade_samples =
                (sample_rate as f32 * nf_correction::BYPASS_CROSSFADE_MS / 1_000.0) as usize;
            for _ in 0..3 {
                fill_monitor_sine(&mut toggled_left, &mut toggled_right, sample_rate, frame);
                fill_monitor_sine(
                    &mut reference_left,
                    &mut reference_right,
                    sample_rate,
                    frame,
                );
                frame += BLOCK;
                toggled.process_block(&mut toggled_left, &mut toggled_right, &active);
                reference.process_block(&mut reference_left, &mut reference_right, &active);
                for index in 0..BLOCK {
                    on_samples += 1;
                    if on_samples >= fade_samples {
                        max_after_fade =
                            max_after_fade.max((toggled_left[index] - reference_left[index]).abs());
                    }
                }
            }
        });

        assert!(
            max_after_fade <= 1.0e-6,
            "{sample_rate} Hz: after fade-on differs from never-toggled reference by {max_after_fade}"
        );
    }
}

#[test]
fn legacy_correction_mid_fade_flip_stays_continuous() {
    use crate::test_alloc::assert_no_alloc;

    let active = MonitorSettings::default();
    let off = MonitorSettings {
        bypass: true,
        ..MonitorSettings::default()
    };
    const MAX_BLOCK: usize = 256;
    for sample_rate in [44_100_u32, 48_000] {
        let mut processor = MonitorProcessor::new(sample_rate);
        processor.set_banks(legacy_correction_bank(sample_rate));
        let mut left = vec![0.0_f32; MAX_BLOCK];
        let mut right = vec![0.0_f32; MAX_BLOCK];
        let mut frame = 0_usize;
        let mut previous = 0.0_f32;
        let mut normal_step = 0.0_f32;
        assert_no_alloc(|| {
            for _ in 0..12 {
                fill_monitor_sine(&mut left, &mut right, sample_rate, frame);
                frame += MAX_BLOCK;
                processor.process_block(&mut left, &mut right, &active);
            }
            previous = left[MAX_BLOCK - 1];
            fill_monitor_sine(&mut left, &mut right, sample_rate, frame);
            frame += MAX_BLOCK;
            processor.process_block(&mut left, &mut right, &active);
            for sample in &left {
                normal_step = normal_step.max((sample - previous).abs());
                previous = *sample;
            }
        });

        let step = crossfade_step(sample_rate);
        let mut worst = 0.0_f32;
        let mut mix_after_off = 0.0_f64;
        let mut mix_after_on = 0.0_f64;
        let mut mix_after_flip = 0.0_f64;
        assert_no_alloc(|| {
            // Off 256, on 128, off 100 mid-fade, then finish with on.
            let sequence = [(256_usize, &off), (128, &active), (100, &off)];
            for (index, (frames, settings)) in sequence.into_iter().enumerate() {
                fill_monitor_sine(
                    &mut left[..frames],
                    &mut right[..frames],
                    sample_rate,
                    frame,
                );
                frame += frames;
                processor.process_block(&mut left[..frames], &mut right[..frames], settings);
                match index {
                    0 => mix_after_off = processor.chain_mix,
                    1 => mix_after_on = processor.chain_mix,
                    _ => mix_after_flip = processor.chain_mix,
                }
                for sample in &left[..frames] {
                    worst = worst.max((sample - previous).abs());
                    previous = *sample;
                }
            }
            let frames = 256;
            fill_monitor_sine(
                &mut left[..frames],
                &mut right[..frames],
                sample_rate,
                frame,
            );
            frame += frames;
            processor.process_block(&mut left[..frames], &mut right[..frames], &active);
            for sample in &left[..frames] {
                worst = worst.max((sample - previous).abs());
                previous = *sample;
            }
        });
        let limit = normal_step * 1.1 + 1.0e-4;
        assert!(
            worst <= limit,
            "{sample_rate} Hz: mid-fade flip stepped {worst}, normal {normal_step}"
        );
        // Each reversal continues from the current mix position by one
        // sample-step, rather than restarting or jumping.
        assert!((mix_after_off - (1.0 - 256.0 * step)).abs() < 1.0e-12);
        assert!((mix_after_on - (mix_after_off + 128.0 * step)).abs() < 1.0e-12);
        assert!((mix_after_flip - (mix_after_on - 100.0 * step)).abs() < 1.0e-12);
        assert_eq!(processor.chain_mix, 1.0);
    }
}

#[test]
fn legacy_correction_toggle_processing_does_not_allocate_or_free() {
    use crate::test_alloc::assert_no_alloc;

    const BLOCK: usize = 512;
    for sample_rate in [44_100_u32, 48_000] {
        let mut processor = MonitorProcessor::new(sample_rate);
        processor.set_banks(legacy_correction_bank(sample_rate));
        let active = MonitorSettings::default();
        let off = MonitorSettings {
            correction_enabled: false,
            ..MonitorSettings::default()
        };
        let mut left = vec![0.0_f32; BLOCK];
        let mut right = vec![0.0_f32; BLOCK];
        let mut frame = 0_usize;
        assert_no_alloc(|| {
            for settings in [active, off, off, active, active, off, active, active] {
                fill_monitor_sine(&mut left, &mut right, sample_rate, frame);
                frame += BLOCK;
                processor.process_block(&mut left, &mut right, &settings);
            }
        });
    }
}
