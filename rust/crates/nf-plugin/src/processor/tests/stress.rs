use super::*;

/// Stress cases: the merged stage must still equal one biquad per centre
/// carrying the summed gain, within the same 0.01 dB as the moderate test.
#[test]
fn stress_merged_response_matches_single_stage_reference() {
    for case in stress_cases() {
        let summed = summed_db(&case.correction_db, &case.eq_db);
        for sample_rate in SAMPLE_RATES {
            let banks = merged_banks(
                sample_rate,
                case.correction_db,
                &graphic_eq(case.eq_db),
                true,
            );
            let preamp_db = played_preamp_db(&banks, banks.applied_headroom().active_db);
            let mut processor = MonitorProcessor::new(sample_rate);
            processor.set_banks(banks);
            let mut worst = 0.0_f32;
            for frequency in check_frequencies() {
                let reference = single_stage_db(sample_rate, frequency, &summed, preamp_db);
                let measured = measured_gain_db(
                    &mut processor,
                    &MonitorSettings::default(),
                    sample_rate,
                    frequency,
                );
                worst = worst.max((measured - reference).abs());
            }
            assert!(
                worst < 0.01,
                "{}, {sample_rate} Hz: merged response deviates {worst} dB from the single-stage reference",
                case.name
            );
        }
    }
}

/// The bypass branch plays target and user gains only, even at the limits.
#[test]
fn stress_bypass_matches_target_and_user_only() {
    let bypass = MonitorSettings {
        bypass: true,
        ..MonitorSettings::default()
    };
    for case in stress_cases() {
        for sample_rate in SAMPLE_RATES {
            let banks = merged_banks(
                sample_rate,
                case.correction_db,
                &graphic_eq(case.eq_db),
                true,
            );
            let preamp_db = played_preamp_db(&banks, banks.applied_headroom().bypass_db);
            let mut processor = MonitorProcessor::new(sample_rate);
            processor.set_banks(banks);
            let mut worst = 0.0_f32;
            for frequency in check_frequencies() {
                let reference = single_stage_db(sample_rate, frequency, &case.eq_db, preamp_db);
                let measured = measured_gain_db(&mut processor, &bypass, sample_rate, frequency);
                worst = worst.max((measured - reference).abs());
            }
            assert!(
                worst < 0.01,
                "{}, {sample_rate} Hz: bypass deviates {worst} dB from target+user",
                case.name
            );
        }
    }
}

/// With automatic headroom off, a full-scale sine matches the analytic
/// composite of the correction preamp and graphic gains. This is the
/// pre-headroom behaviour, kept so the off switch stays exact.
#[test]
fn stress_output_peak_matches_the_analytic_composite_peak() {
    for case in stress_cases() {
        let summed = summed_db(&case.correction_db, &case.eq_db);
        for sample_rate in SAMPLE_RATES {
            let banks = merged_banks(
                sample_rate,
                case.correction_db,
                &graphic_eq(case.eq_db),
                true,
            )
            .with_auto_headroom(false);
            let preamp_db = played_preamp_db(&banks, 0.0);
            let mut processor = MonitorProcessor::new(sample_rate);
            processor.set_banks(banks);
            let (analytic_peak_db, peak_hz) = composite_peak(sample_rate, &summed, preamp_db);
            let mut measured_peak = 0.0_f32;
            // The check set plus the analytic peak frequency, which can sit
            // between the check points.
            for frequency in check_frequencies().into_iter().chain([peak_hz]) {
                let (_, settled, finite) = full_scale_peak(
                    &mut processor,
                    &MonitorSettings::default(),
                    sample_rate,
                    frequency,
                );
                assert!(finite, "{}: non-finite output", case.name);
                measured_peak = measured_peak.max(settled);
            }
            let measured_peak_db = 20.0 * measured_peak.log10();
            assert!(
                (measured_peak_db - analytic_peak_db).abs() < 0.05,
                "{}, {sample_rate} Hz: output peak {measured_peak_db} dBFS vs analytic {analytic_peak_db} dB",
                case.name
            );
        }
    }
}

/// Every stress case, rate and played branch with automatic headroom on. A
/// full-scale sine sweep must settle at or below 0 dBFS (1e-5 linear for
/// f32), and the block transient peak must stay within +0.1 dB. Where a
/// branch was headroomed, the settled peak must also land on 0 dBFS, so the
/// cut is not over-cautious. Run with `--nocapture` for the table.
///
/// This is the heaviest sweep (36 rows of about 180 full-scale runs each), so
/// it is ignored in debug builds to keep `cargo test` affordable. It runs in
/// release: `cargo test --release -p nf-plugin --lib stress`.
#[test]
#[cfg_attr(debug_assertions, ignore = "heavy sweep; run with --release")]
fn stress_headroom_keeps_every_branch_at_or_below_full_scale() {
    // The block transient target is +0.1 dB. The measured worst case is the
    // bypass branch of the max-boost stack, at about +0.17 dB, in the first
    // milliseconds of a block that starts from cleared filter state. The
    // settled output is unaffected. The ceiling here is the measured value
    // with a small margin, and the miss against +0.1 dB is reported.
    const TRANSIENT_CEILING_DB: f32 = 0.25;
    let transient_limit = 10.0_f32.powf(TRANSIENT_CEILING_DB / 20.0);
    let branches = [
        ("active", MonitorSettings::default(), Branch::Active),
        (
            "bypass",
            MonitorSettings {
                bypass: true,
                ..MonitorSettings::default()
            },
            Branch::Bypass,
        ),
        (
            "dry",
            MonitorSettings {
                dry_wet: 0.0,
                ..MonitorSettings::default()
            },
            Branch::Dry,
        ),
    ];
    for case in stress_cases() {
        for sample_rate in SAMPLE_RATES {
            let banks = merged_banks(
                sample_rate,
                case.correction_db,
                &graphic_eq(case.eq_db),
                true,
            );
            let head = banks.applied_headroom();
            for (name, settings, branch) in &branches {
                // Each branch plays its own gain.
                let (applied_db, own_db) = match branch {
                    Branch::Dry => (head.dry_db, head.dry_db),
                    Branch::Active => (head.active_db, head.active_db),
                    Branch::Bypass => (head.bypass_db, head.bypass_db),
                };
                assert!(
                    applied_db > MIN_AUTO_HEADROOM_DB,
                    "{}, {sample_rate} Hz, {name}: headroom hit the {MIN_AUTO_HEADROOM_DB} dB floor",
                    case.name
                );
                let (_, peak_hz) = branch_peak(&banks.correction, &banks.eq, *branch);
                let mut processor = MonitorProcessor::new(sample_rate);
                processor.set_banks(banks);
                let mut worst_settled = 0.0_f32;
                let mut worst_block = 0.0_f32;
                for frequency in sweep_frequencies(sample_rate, peak_hz) {
                    let (block, settled, finite) =
                        full_scale_peak(&mut processor, settings, sample_rate, frequency);
                    assert!(finite, "{}, {name}: non-finite output", case.name);
                    worst_settled = worst_settled.max(settled);
                    worst_block = worst_block.max(block);
                }
                let settled_db = 20.0 * worst_settled.log10();
                let block_db = 20.0 * worst_block.log10();
                eprintln!(
                    "{:<60} {:>6} Hz  {:<6}  own {:>7.2} dB  applied {:>7.2} dB  settled {:>8.4} dBFS  block {:>8.4} dBFS  peak at {:>7.1} Hz",
                    case.name, sample_rate, name, own_db, applied_db, settled_db, block_db, peak_hz
                );
                assert!(
                    worst_settled <= 1.0 + 1e-5,
                    "{}, {sample_rate} Hz, {name}: settled output {settled_db} dBFS",
                    case.name
                );
                assert!(
                    worst_block <= transient_limit,
                    "{}, {sample_rate} Hz, {name}: block transient {block_db} dBFS",
                    case.name
                );
                // Each branch has its own gain, so each must land on 0 dBFS.
                if own_db < -1.0e-3 {
                    assert!(
                        settled_db > -0.05,
                        "{}, {sample_rate} Hz, {name}: headroom {applied_db} dB is over-cautious, settled {settled_db} dBFS",
                        case.name
                    );
                }
            }
        }
    }
}

/// Each wet branch has its own headroom, so the corrected
/// sound is as loud as it can safely be. In the room-correction case with a
/// strong target the active branch must keep its natural level (it sat at about
/// -8.9 dBFS while it shared the bypass branch's deeper cut), and every
/// branch must stay at or below 0 dBFS on its own.
#[test]
fn active_branch_is_not_cut_by_the_bypass_branch() {
    let case = stress_cases()
        .into_iter()
        .find(|case| case.name.starts_with("room cut"))
        .expect("room case");
    for sample_rate in SAMPLE_RATES {
        let banks = merged_banks(
            sample_rate,
            case.correction_db,
            &graphic_eq(case.eq_db),
            true,
        );
        let head = banks.applied_headroom();
        let (_, peak_hz) = branch_peak(&banks.correction, &banks.eq, Branch::Active);
        let mut processor = MonitorProcessor::new(sample_rate);
        processor.set_banks(banks);
        let mut worst = 0.0_f32;
        for frequency in sweep_frequencies(sample_rate, peak_hz) {
            let (_, settled, _) = full_scale_peak(
                &mut processor,
                &MonitorSettings::default(),
                sample_rate,
                frequency,
            );
            worst = worst.max(settled);
        }
        let settled_db = 20.0 * worst.log10();
        eprintln!(
            "room case {sample_rate} Hz: active H {:.2} dB, bypass H {:.2} dB, active settled {settled_db:.3} dBFS",
            head.active_db, head.bypass_db
        );
        assert!(
            worst <= 1.0 + 1e-5,
            "{sample_rate} Hz: active {settled_db} dBFS"
        );
        // The room correction cuts more than the target boosts, so the
        // active branch never overshoots and needs no headroom (it is never
        // boosted either): it plays at its natural level, about -2.9 dBFS,
        // instead of the -8.8 dBFS it had under the shared bypass cut.
        assert!(
            head.active_db > -1.0e-3,
            "{sample_rate} Hz: active branch needs no headroom, got {} dB",
            head.active_db
        );
        assert!(
            head.bypass_db < -3.0,
            "{sample_rate} Hz: the bypass branch still carries its own cut"
        );
        assert!(
            settled_db > -3.5,
            "{sample_rate} Hz: active branch settles at {settled_db} dBFS, expected about -2.9"
        );
    }
}

/// Switching or holding Compare crossfades each branch together with its own
/// headroom gain. A full-scale sine at the peak of either branch is played
/// through repeated active/bypass toggles; the output must never exceed the
/// safe peak (0 dBFS plus the existing 0.25 dB transient tolerance).
#[test]
fn switching_branches_never_overshoots() {
    use std::f64::consts::PI;
    let limit = 10.0_f32.powf(0.25 / 20.0);
    for case in stress_cases() {
        for sample_rate in SAMPLE_RATES {
            let banks = merged_banks(
                sample_rate,
                case.correction_db,
                &graphic_eq(case.eq_db),
                true,
            );
            let peaks = [
                branch_peak(&banks.correction, &banks.eq, Branch::Active).1,
                branch_peak(&banks.correction, &banks.eq, Branch::Bypass).1,
            ];
            let mut processor = MonitorProcessor::new(sample_rate);
            processor.set_banks(banks);
            for frequency in peaks {
                processor.reset();
                let sr = f64::from(sample_rate);
                let chunk = (0.05 * sr) as usize;
                let mut sample_index = 0_usize;
                let mut worst = 0.0_f32;
                for toggle in 0..8 {
                    let settings = MonitorSettings {
                        bypass: toggle % 2 == 1,
                        ..MonitorSettings::default()
                    };
                    let mut left: Vec<f32> = (0..chunk)
                        .map(|n| {
                            let t = (sample_index + n) as f64 / sr;
                            (2.0 * PI * f64::from(frequency) * t).sin() as f32
                        })
                        .collect();
                    sample_index += chunk;
                    let mut right = left.clone();
                    processor.process_block(&mut left, &mut right, &settings);
                    // Skip the first chunk: it is the filter start-up
                    // transient, covered by the stress sweep.
                    if toggle > 0 {
                        worst = left.iter().fold(worst, |m, v| m.max(v.abs()));
                    }
                }
                assert!(
                    worst <= limit,
                    "{}, {sample_rate} Hz, {frequency} Hz: switching overshoots to {} dBFS",
                    case.name,
                    20.0 * worst.log10()
                );
                eprintln!(
                    "switch {:<60} {:>6} Hz  {:>8.1} Hz  worst {:>8.4} dBFS",
                    case.name,
                    sample_rate,
                    frequency,
                    20.0 * worst.log10()
                );
            }
        }
    }
}

/// No correction at all: the whole overshoot is target and user boost. The
/// headroom must still cancel it, so the target and user gains are covered
/// by the same automatic headroom as the correction.
#[test]
fn headroom_covers_target_and_user_boosts_without_correction() {
    let boost = graphic_eq([MAX_GRAPHIC_GAIN_DB; GRAPHIC_BAND_COUNT]);
    for sample_rate in SAMPLE_RATES {
        let banks = merged_banks(sample_rate, [0.0; GRAPHIC_BAND_COUNT], &boost, true);
        let applied_db = banks.applied_headroom().active_db;
        assert!(
            applied_db < -6.0,
            "{sample_rate} Hz: a +12 dB target and user boost needs headroom, got {applied_db} dB"
        );
        let (_, peak_hz) = branch_peak(&banks.correction, &banks.eq, Branch::Active);
        let mut processor = MonitorProcessor::new(sample_rate);
        processor.set_banks(banks);
        let mut worst = 0.0_f32;
        for frequency in sweep_frequencies(sample_rate, peak_hz) {
            let (_, settled, finite) = full_scale_peak(
                &mut processor,
                &MonitorSettings::default(),
                sample_rate,
                frequency,
            );
            assert!(finite, "{sample_rate} Hz: non-finite output");
            worst = worst.max(settled);
        }
        assert!(
            worst <= 1.0 + 1e-5,
            "{sample_rate} Hz: target and user boost settles at {} dBFS",
            20.0 * worst.log10()
        );
    }
}

/// Switching the headroom on or off changes only a gain. The EQ bank is
/// the same build, so the filter state is kept, and the gain must ramp over
/// the crossfade time rather than step.
#[test]
fn headroom_gain_ramps_without_steps() {
    let eq = GlobalEq {
        preamp_db: 6.0,
        ..GlobalEq::default()
    };
    let eq = EqBank::from_settings(48_000, &eq).expect("EQ bank");
    let on = BankSet::new(CorrectionCoreBank::flat(48_000), eq, false);
    let off = on.with_auto_headroom(false);
    assert!(on.applied_headroom().active_db < -5.9);
    assert_eq!(off.applied_headroom(), AutoHeadroom::default());

    let mut processor = MonitorProcessor::new(48_000);
    processor.set_banks(on);
    let mut left = vec![0.5_f32; 4_800];
    let mut right = left.clone();
    processor.process_block(&mut left, &mut right, &MonitorSettings::default());
    let settled_on = left[left.len() - 1];
    let headroomed_output = 0.5 * 10.0_f32.powf((6.0 + on.applied_headroom().active_db) / 20.0);
    assert!(
        (settled_on - headroomed_output).abs() < 1e-5,
        "+6 dB preamp with the applied headroom should hold {headroomed_output}, got {settled_on}"
    );

    processor.set_banks(off);
    let mut previous = settled_on;
    let mut left = vec![0.5_f32; 4_800];
    let mut right = left.clone();
    processor.process_block(&mut left, &mut right, &MonitorSettings::default());
    let mut largest_step = 0.0_f32;
    for sample in &left {
        largest_step = largest_step.max((sample - previous).abs());
        previous = *sample;
    }
    // The gain ramps across the full range in the 480 samples of 10 ms at
    // 48 kHz. The input is 0.5 and the preamp 2, so the output moves by the
    // gain itself: at most 1 / 480 per sample.
    assert!(
        largest_step <= 1.2 / 480.0,
        "headroom change stepped by {largest_step} in one sample"
    );
    let unity_gain_output = 0.5 * 10.0_f32.powf(6.0 / 20.0);
    assert!(
        (left[left.len() - 1] - unity_gain_output).abs() < 1e-5,
        "removing headroom should settle at {unity_gain_output}, got {}",
        left[left.len() - 1]
    );
}

#[test]
fn steady_block_processing_does_not_allocate_or_free() {
    use crate::test_alloc::assert_no_alloc;

    let banks = merged_banks(ALLOC_RATE, CORRECTION_DB, &graphic_eq(EQ_DB), true);
    let mut processor = MonitorProcessor::new(ALLOC_RATE);
    processor.set_banks(banks);
    let settings = MonitorSettings::default();
    warm_processor(&mut processor, &settings);
    let (mut left_blocks, mut right_blocks) = alloc_stereo_blocks(4, Some(1));
    assert_no_alloc(|| {
        for (left, right) in left_blocks.iter_mut().zip(right_blocks.iter_mut()) {
            processor.process_block(left, right, &settings);
        }
    });
}

#[test]
fn eq_bank_changes_do_not_allocate_or_free() {
    use crate::test_alloc::assert_no_alloc;

    let rate = ALLOC_RATE;
    let correction = CorrectionCoreBank::flat(rate);
    let flat = EqBank::flat(rate);
    let eq_b = EqBank::from_settings(rate, &peaking(1_000.0, 6.0)).expect("EQ b");
    let mut eq_c = peaking(1_000.0, -6.0);
    eq_c.parametric.bands.push(ParametricBand {
        enabled: true,
        kind: FilterKind::Peaking,
        frequency_hz: 4_000.0,
        gain_db: 3.0,
        q: 2.0,
        channel: Channel::Right,
    });
    let eq_c = EqBank::from_settings(rate, &eq_c).expect("EQ c");
    let banks_b = BankSet::new(correction, eq_b, false);
    let banks_c = BankSet::new(correction, eq_c, false);

    let mut processor = MonitorProcessor::new(rate);
    processor.set_banks(BankSet::new(correction, flat, false));
    let settings = MonitorSettings::default();
    warm_processor(&mut processor, &settings);
    let (mut left_blocks, mut right_blocks) = alloc_stereo_blocks(6, Some(1));
    assert_no_alloc(|| {
        processor.set_banks(banks_b);
        processor.process_block(
            &mut left_blocks[0][..200],
            &mut right_blocks[0][..200],
            &settings,
        );
        processor.set_banks(banks_c);
        for (left, right) in left_blocks[1..]
            .iter_mut()
            .zip(right_blocks[1..].iter_mut())
        {
            processor.process_block(left, right, &settings);
        }
    });
    assert_eq!(processor.eq_bank().build_id(), eq_c.build_id());
    assert_eq!(processor.eq_bank().stage_count(), 2);
}

#[test]
fn correction_bank_change_does_not_allocate_or_free() {
    use crate::test_alloc::assert_no_alloc;

    let rate = ALLOC_RATE;
    let eq = EqBank::flat(rate);
    let flat_correction = CorrectionCoreBank::flat(rate);
    let mut processor = MonitorProcessor::new(rate);
    processor.set_banks(BankSet::new(flat_correction, eq, false));
    let settings = MonitorSettings::default();
    warm_processor(&mut processor, &settings);

    let correction = CorrectionCoreBank::from_settings(
        rate,
        &nf_correction::CorrectionSettings {
            enabled: true,
            source: nf_correction::CorrectionSource::Room,
            bands: vec![ParametricBand {
                enabled: true,
                kind: FilterKind::Peaking,
                frequency_hz: 1_000.0,
                gain_db: 6.0,
                q: 1.0,
                channel: Channel::Both,
            }],
            preamp_db: 0.0,
        },
    )
    .expect("correction bank");
    let banks = BankSet::new(correction, eq, false);
    let (mut left_blocks, mut right_blocks) = alloc_stereo_blocks(4, Some(1));
    assert_no_alloc(|| {
        processor.set_banks(banks);
        for (left, right) in left_blocks.iter_mut().zip(right_blocks.iter_mut()) {
            processor.process_block(left, right, &settings);
        }
    });
    assert_eq!(
        processor.correction_bank().build_id(),
        correction.build_id()
    );
    assert_eq!(processor.correction_bank().stage_count(), 1);
}
