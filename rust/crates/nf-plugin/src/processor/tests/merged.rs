use super::*;

#[test]
fn merged_active_response_matches_single_stage_reference() {
    let mut summed = CORRECTION_DB;
    for (slot, eq) in summed.iter_mut().zip(EQ_DB.iter()) {
        *slot += eq;
    }
    for sample_rate in [44_100_u32, 48_000, 96_000] {
        let banks = merged_banks(sample_rate, CORRECTION_DB, &graphic_eq(EQ_DB), true);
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
            "{sample_rate} Hz: merged response deviates {worst} dB from the single-stage reference"
        );
    }
}

#[test]
fn bypass_response_is_target_and_user_only() {
    let bypass = MonitorSettings {
        bypass: true,
        ..MonitorSettings::default()
    };
    for sample_rate in [44_100_u32, 48_000, 96_000] {
        let banks = merged_banks(sample_rate, CORRECTION_DB, &graphic_eq(EQ_DB), true);
        // Bypass keeps the correction preamp for level matching, and removes
        // only the correction's graphic gains from the wet branch. Its own
        // headroom is added on top.
        let preamp_db = played_preamp_db(&banks, banks.applied_headroom().bypass_db);
        let mut processor = MonitorProcessor::new(sample_rate);
        processor.set_banks(banks);
        let mut worst = 0.0_f32;
        for frequency in check_frequencies() {
            let reference = single_stage_db(sample_rate, frequency, &EQ_DB, preamp_db);
            let measured = measured_gain_db(&mut processor, &bypass, sample_rate, frequency);
            worst = worst.max((measured - reference).abs());
        }
        assert!(
            worst < 0.01,
            "{sample_rate} Hz: bypass response deviates {worst} dB from target+user"
        );
    }
}

#[test]
fn disabled_correction_bank_does_not_apply_merged_graphic_gains() {
    // The correction switch can be on while its bank is disabled. The
    // merged graphic gains belong to that bank and must not play either.
    let banks = merged_banks(48_000, CORRECTION_DB, &graphic_eq(EQ_DB), false);
    let preamp_db = played_preamp_db(&banks, banks.applied_headroom().bypass_db);
    let mut processor = MonitorProcessor::new(48_000);
    processor.set_banks(banks);
    for frequency in GRAPHIC_FREQUENCIES_HZ {
        let reference = single_stage_db(48_000, frequency, &EQ_DB, preamp_db);
        let measured = measured_gain_db(
            &mut processor,
            &MonitorSettings::default(),
            48_000,
            frequency,
        );
        assert!(
            (measured - reference).abs() < 0.01,
            "{frequency} Hz: disabled bank played {measured} dB, expected {reference} dB"
        );
    }
}

#[test]
fn split_response_helpers_match_their_branches() {
    let mut summed = CORRECTION_DB;
    for (slot, eq) in summed.iter_mut().zip(EQ_DB.iter()) {
        *slot += eq;
    }
    let processor = merged_processor(48_000, CORRECTION_DB, &graphic_eq(EQ_DB), true);
    let eq = processor.eq_bank();
    let eq_preamp_db = 20.0 * eq.preamp_linear().log10();
    for frequency in check_frequencies() {
        let active = single_stage_db(48_000, frequency, &summed, eq_preamp_db);
        let bypassed = single_stage_db(48_000, frequency, &EQ_DB, eq_preamp_db);
        assert!((eq.response_db(frequency) - active).abs() < 1e-3);
        assert!((eq.bypass_response_db(frequency) - bypassed).abs() < 1e-3);
    }
}

#[test]
fn zero_merged_gains_are_bit_exact_identity() {
    let correction = CorrectionCoreBank::from_settings_with_merged_graphic(
        48_000,
        &nf_correction::CorrectionSettings {
            enabled: true,
            source: nf_correction::CorrectionSource::Headphone,
            bands: Vec::new(),
            preamp_db: 0.0,
        },
        [0.0; GRAPHIC_BAND_COUNT],
    )
    .expect("zero correction");
    let eq = EqBank::from_settings_with_correction(
        48_000,
        &GlobalEq::default(),
        &correction.merged_graphic_db(),
    )
    .expect("zero EQ");
    let mut processor = MonitorProcessor::new(48_000);
    processor.set_banks(BankSet::new(correction, eq, false));

    let input: Vec<f32> = (0..512).map(|n| (n as f32 * 0.37).sin() * 0.5).collect();
    for settings in [
        MonitorSettings::default(),
        MonitorSettings {
            bypass: true,
            ..MonitorSettings::default()
        },
    ] {
        let mut left = input.clone();
        let mut right = input.clone();
        process_settled(&mut processor, &mut left, &mut right, &settings);
        assert_eq!(bits(&left), bits(&input));
        assert_eq!(bits(&right), bits(&input));
    }
}

#[test]
fn merged_gains_are_validated_on_the_control_thread() {
    let eq = GlobalEq::default();
    let mut gains = [0.0_f32; GRAPHIC_BAND_COUNT];
    assert!(EqBank::from_settings_with_correction(48_000, &eq, &gains).is_ok());
    gains[2] = f32::NAN;
    assert!(EqBank::from_settings_with_correction(48_000, &eq, &gains).is_err());
    gains[2] = 20.0;
    assert!(EqBank::from_settings_with_correction(48_000, &eq, &gains).is_ok());
    gains[2] = 20.5;
    assert!(EqBank::from_settings_with_correction(48_000, &eq, &gains).is_err());
}
