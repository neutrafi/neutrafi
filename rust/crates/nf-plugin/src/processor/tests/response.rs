use super::*;

#[test]
fn invalid_sample_rate_is_rejected() {
    assert!(MonitorProcessor::new(48_000)
        .set_sample_rate(1_000, &GlobalEq::default())
        .is_err());
}

#[test]
fn flat_bank_response_is_zero_db() {
    let bank = EqBank::flat(48_000);
    for frequency in [20.0, 100.0, 1_000.0, 10_000.0, 20_000.0] {
        assert!(bank.response_db(frequency).abs() < 0.001);
    }
}

#[test]
fn eq_cascade_keeps_f64_precision_between_stages() {
    let eq = GlobalEq {
        preamp_db: -2.0,
        graphic: nf_eq::GraphicEq {
            enabled: true,
            bands_db: vec![-1.5, -2.0, -1.0, -3.0, -2.5, -1.0, -2.0, -3.5, -1.5, -2.0],
        },
        parametric: nf_eq::ParametricEq {
            enabled: true,
            bands: (0..MAX_PARAMETRIC_BANDS)
                .map(|index| ParametricBand {
                    enabled: true,
                    kind: FilterKind::Peaking,
                    frequency_hz: 30.0 * 2.0_f32.powf(index as f32 * 0.55),
                    gain_db: -2.0 - (index % 5) as f32,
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
    let eq_bank = EqBank::from_settings(48_000, &eq).expect("EQ bank");
    let mut processor = MonitorProcessor::new(48_000);
    processor.set_banks(
        BankSet::new(CorrectionCoreBank::flat(48_000), eq_bank, false).with_auto_headroom(false),
    );

    let frames = 1_024;
    let mut input = vec![0.0_f32; frames * 2];
    for frame in 0..frames {
        let value = 0.05 * ((frame as f32 * 0.011).sin() + (frame as f32 * 0.29).sin());
        input[frame * 2] = value;
        input[frame * 2 + 1] = -value;
    }
    let mut left: Vec<f32> = input.iter().step_by(2).copied().collect();
    let mut right: Vec<f32> = input.iter().skip(1).step_by(2).copied().collect();
    process_settled(
        &mut processor,
        &mut left,
        &mut right,
        &MonitorSettings::default(),
    );

    let preamp = eq_bank.preamp_gain();
    let mut stages = Vec::new();
    for (index, gain) in eq.graphic.bands_db.iter().enumerate() {
        if gain.abs() >= 0.0001 {
            stages.push((
                BiquadCoeffs::new(
                    FilterKind::Peaking,
                    48_000.0,
                    GRAPHIC_FREQUENCIES_HZ[index],
                    *gain,
                    1.0,
                ),
                Channel::Both,
            ));
        }
    }
    for band in &eq.parametric.bands {
        stages.push((
            BiquadCoeffs::new(band.kind, 48_000.0, band.frequency_hz, band.gain_db, band.q),
            band.channel,
        ));
    }
    let mut states = [
        vec![(0.0_f64, 0.0_f64); stages.len()],
        vec![(0.0_f64, 0.0_f64); stages.len()],
    ];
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
            let actual = if channel == 0 {
                left[frame]
            } else {
                right[frame]
            };
            assert_eq!(
                actual.to_bits(),
                finalize(value).to_bits(),
                "frame {frame} channel {channel}"
            );
        }
    }
}

#[test]
fn response_db_matches_the_filter_bank_at_the_band_centre() {
    let eq = peaking(1_000.0, 6.0);
    let bank = EqBank::from_settings(48_000, &eq).expect("valid bank");
    let at_centre = bank.response_db(1_000.0);
    assert!(
        (at_centre - 6.0).abs() < 0.2,
        "peaking response at centre was {at_centre} dB"
    );
    assert!(bank.response_db(20.0).abs() < 0.1);
}

#[test]
fn meter_latches_clip_and_exposes_the_block_peak() {
    let meter = MeterState::new();
    meter.record(0.5, 0.25);
    let (left, right) = meter.peaks();
    assert!((left - 0.5).abs() < f32::EPSILON);
    assert!((right - 0.25).abs() < f32::EPSILON);
    assert!(!meter.is_clipped());

    meter.record(1.2, 0.1);
    assert!(meter.is_clipped());
    meter.clear_clip();
    assert!(!meter.is_clipped());
}

#[test]
fn processor_records_the_output_peak_after_processing() {
    let mut processor = processor_with(&peaking(1_000.0, 0.0));
    let mut left = vec![0.25_f32; 16];
    let mut right = vec![0.5_f32; 16];
    process_settled(
        &mut processor,
        &mut left,
        &mut right,
        &MonitorSettings::default(),
    );
    let (peak_l, peak_r) = processor.meter().peaks();
    assert!((peak_l - 0.25).abs() < 1e-6);
    assert!((peak_r - 0.5).abs() < 1e-6);
}
