use super::*;

#[test]
pub(super) fn adopting_does_not_allocate_or_free_on_the_audio_thread() {
    let (mut control, mut chain) = setup(peak_eq(3.0));
    let input = vec![0.05_f32; 1024];
    let mut output = vec![0.0_f32; 1024];
    chain.process(&input, &mut output, 512);

    // Includes a layout change so both adoption paths are exercised.
    for (i, gain) in [4.0_f32, 5.0, 0.0, 6.0].into_iter().enumerate() {
        let mut eq = peak_eq(gain);
        if i == 2 {
            eq.parametric.bands.clear();
        }
        control.set_eq(eq);
        assert_no_alloc(|| chain.process(&input, &mut output, 512));
    }

    let loud = vec![2.0_f32; 1024];
    assert_no_alloc(|| chain.process(&loud, &mut output, 512));
}

pub(super) fn alloc_signal_blocks(count: usize, burst_block: Option<usize>) -> Vec<Vec<f32>> {
    (0..count)
        .map(|block| {
            let mut samples = vec![0.0_f32; 1024];
            for frame in 0..512 {
                let index = block * 512 + frame;
                let t = index as f32 / RATE as f32;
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
pub(super) fn live_chain_steady_state_does_not_allocate_or_free() {
    let (_control, mut chain) = chain_with_correction();
    warm_chain(&mut chain);
    let blocks = alloc_signal_blocks(4, Some(3));
    let mut output = vec![0.0_f32; 1024];
    assert_no_alloc(|| {
        for block in &blocks {
            chain.process(block, &mut output, 512);
        }
    });
    assert!(chain.limiter.gain < 1.0, "burst should drive the limiter");
    assert!(output.iter().all(|sample| sample.is_finite()));
}

#[test]
pub(super) fn correction_bank_published_mid_stream_does_not_allocate_or_free() {
    let (mut control, mut chain) = setup(GlobalEq::default());
    warm_chain(&mut chain);
    let initial_build = chain.correction.bank().build_id();
    control
        .set_settings(CorrectionSettings {
            enabled: true,
            source: CorrectionSource::Headphone,
            bands: vec![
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
            ],
            preamp_db: 0.0,
        })
        .expect("settings");
    let blocks = alloc_signal_blocks(4, Some(3));
    let mut output = vec![0.0_f32; 1024];
    assert_no_alloc(|| {
        for block in &blocks {
            chain.process(block, &mut output, 512);
        }
    });
    assert_ne!(chain.correction.bank().build_id(), initial_build);
    assert_eq!(chain.correction.bank().stage_count(), 2);
}

#[test]
pub(super) fn eq_layout_change_and_handback_do_not_allocate_or_free() {
    let (mut control, mut chain) = setup(GlobalEq::default());
    warm_chain(&mut chain);
    let mut layout_eq = GlobalEq::default();
    layout_eq.parametric.bands = vec![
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
    control.set_eq(layout_eq);
    let first_blocks = alloc_signal_blocks(1, Some(0));
    let mut output = vec![0.0_f32; 1024];
    assert_no_alloc(|| {
        chain.process(&first_blocks[0], &mut output, 512);
    });
    assert_eq!(chain.eq.stage_count(), 2);
    assert!(chain.eq_previous.is_some());
    assert_eq!(chain.eq_mix, 1.0);

    let mut same_layout = GlobalEq::default();
    same_layout.parametric.bands = vec![
        ParametricBand {
            enabled: true,
            kind: FilterKind::Peaking,
            frequency_hz: 120.0,
            gain_db: 9.0,
            q: 1.0,
            channel: Channel::Both,
        },
        ParametricBand {
            enabled: true,
            kind: FilterKind::Peaking,
            frequency_hz: 5_000.0,
            gain_db: -3.0,
            q: 3.0,
            channel: Channel::Right,
        },
    ];
    control.set_eq(same_layout);
    let next_blocks = alloc_signal_blocks(2, Some(1));
    let mut output = vec![0.0_f32; 1024];
    assert_no_alloc(|| {
        for block in &next_blocks {
            chain.process(block, &mut output, 512);
        }
    });
    assert_eq!(chain.eq.settings().parametric.bands[0].gain_db, 9.0);
    assert!(chain.eq_previous.is_some());
    assert!(
        chain.eq_consumer.read().engine.is_some(),
        "the parked engine should be handed back through the next packet"
    );
}

#[test]
pub(super) fn same_layout_eq_update_does_not_allocate_or_free() {
    let (mut control, mut chain) = setup(peak_eq(3.0));
    warm_chain(&mut chain);
    control.set_eq(peak_eq(6.0));
    let blocks = alloc_signal_blocks(3, Some(2));
    let mut output = vec![0.0_f32; 1024];
    assert_no_alloc(|| {
        for block in &blocks {
            chain.process(block, &mut output, 512);
        }
    });
    assert_eq!(chain.eq.settings().parametric.bands[0].gain_db, 6.0);
    assert_eq!(chain.eq_mix, 1.0);
    assert!(chain.eq_previous.is_some());
}

#[test]
pub(super) fn limiter_ceiling_change_does_not_allocate_or_free() {
    let mut control = CorrectionControl::default();
    let ceiling = control.limiter_ceiling_flag();
    let runtime = control.prepare_session(RATE).expect("session");
    let mut chain = LiveChain::new(runtime);
    chain.prepare(f64::from(RATE), 512);
    warm_chain(&mut chain);
    ceiling.store((-6.0_f32).to_bits(), Ordering::Relaxed);
    let blocks = alloc_signal_blocks(4, Some(1));
    let mut output = vec![0.0_f32; 1024];
    assert_no_alloc(|| {
        for block in &blocks {
            chain.process(block, &mut output, 512);
        }
    });
    let limit = limiter_ceiling_gain(-6.0);
    assert!(
        output
            .iter()
            .all(|sample| sample.is_finite() && sample.abs() <= limit + 1e-5),
        "a -6 dB ceiling must bound the output"
    );
    assert!(chain.limiter.gain < 1.0);
}

#[test]
pub(super) fn oversized_fail_open_path_does_not_allocate_or_free() {
    let (_control, mut chain) = setup(GlobalEq::default());
    warm_chain(&mut chain);
    let frames = 5_000;
    let mut input = vec![0.0_f32; frames * 2];
    for frame in 0..frames {
        let t = frame as f32 / RATE as f32;
        let mut left = 0.98 * (2.0 * std::f32::consts::PI * 997.0 * t).sin();
        let mut right = 0.95 * (2.0 * std::f32::consts::PI * 1499.0 * t + 0.5).sin();
        if (2_000..3_000).contains(&frame) {
            left = if (frame / 8) % 2 == 0 { 2.0 } else { -2.0 };
            right = -left;
        }
        input[frame * 2] = left;
        input[frame * 2 + 1] = right;
    }
    let mut output = vec![0.0_f32; frames * 2];
    assert!(frames * 2 > chain.scratch.len());
    assert_no_alloc(|| {
        for _ in 0..2 {
            chain.process(&input, &mut output, frames);
        }
    });
    assert!(chain.limiter.gain < 1.0);
    assert!(output
        .iter()
        .all(|sample| sample.is_finite() && sample.abs() <= 1.0 + 1e-5));
}

#[test]
pub(super) fn true_peak_limiter_process_does_not_allocate_or_free() {
    let mut limiter = TruePeakLimiter::new(f64::from(RATE));
    limiter.set_ceiling_dbfs(-3.0);
    let ceiling = limiter_ceiling_gain(-3.0);
    let mut warm = vec![2.0_f32; 1024];
    for _ in 0..2 {
        limiter.process(&mut warm);
    }
    let mut blocks: Vec<Vec<f32>> = (0..4)
        .map(|block| {
            let mut samples = vec![0.0_f32; 1024];
            for frame in 0..512 {
                let index = block * 512 + frame;
                let t = index as f32 / RATE as f32;
                samples[frame * 2] = 2.0 * (2.0 * std::f32::consts::PI * 997.0 * t).sin();
                samples[frame * 2 + 1] = 2.0 * (2.0 * std::f32::consts::PI * 1499.0 * t).sin();
            }
            samples
        })
        .collect();
    assert_no_alloc(|| {
        for block in &mut blocks {
            limiter.process(block);
        }
    });
    assert!(limiter.gain < 1.0);
    assert!(blocks
        .iter()
        .flatten()
        .all(|sample| { sample.is_finite() && sample.abs() <= ceiling + 1e-5 }));
}
