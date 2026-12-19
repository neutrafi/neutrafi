use super::*;

#[test]
pub(super) fn a_boosted_mix_is_limited_at_full_scale() {
    let (control, mut chain) = setup(GlobalEq::default());
    let clips = control.clip_counter();
    let mut output = vec![0.0_f32; 1024];
    let boosted = vec![2.0_f32; 1024];
    chain.process(&boosted, &mut output, 512);
    assert!(output.iter().all(|sample| sample.abs() <= 1.0));
    assert!(output
        .iter()
        .all(|sample| sample.abs() < 1.0 || sample == &0.0));
    assert_eq!(clips.load(Ordering::Relaxed), 0);
}

#[test]
pub(super) fn output_at_full_scale_counts_a_clipped_block_without_allocating() {
    let (control, mut chain) = setup(GlobalEq::default());
    let clips = control.clip_counter();
    let mut output = vec![0.0_f32; 1024];
    chain.process(&vec![0.5_f32; 1024], &mut output, 512);
    assert_eq!(clips.load(Ordering::Relaxed), 0);

    // A limited input past full scale stays under full scale and is not counted.
    let loud = vec![1.2_f32; 1024];
    assert_no_alloc(|| chain.process(&loud, &mut output, 512));
    assert!(!reaches_full_scale(&output));
    assert_eq!(clips.load(Ordering::Relaxed), 0);

    // The oversized fail-open path is limited too.
    let big = vec![-1.5_f32; 20_000];
    let mut out = vec![0.0_f32; 20_000];
    chain.process(&big, &mut out, 10_000);
    assert_eq!(clips.load(Ordering::Relaxed), 0);
    assert!(!reaches_full_scale(&out));
    assert!(!reaches_full_scale(&[0.999, -0.999, 0.0]));
    assert!(reaches_full_scale(&[0.0, -1.0]));
}

#[test]
pub(super) fn input_at_full_scale_through_a_flat_chain_counts_clipping() {
    let (control, mut chain) = setup(GlobalEq::default());
    let clips = control.clip_counter();
    let mut output = vec![0.0_f32; 1024];
    chain.process(&vec![1.0_f32; 1024], &mut output, 512);
    assert_eq!(clips.load(Ordering::Relaxed), 1);
    // Oversized path: exactly full scale counts.
    let mut big = vec![1.0_f32; 10_000];
    let mut out = vec![0.0_f32; 10_000];
    chain.process(&big, &mut out, 5_000);
    assert_eq!(clips.load(Ordering::Relaxed), 2);
    // Above full scale does not count.
    big.fill(1.1);
    chain.process(&big, &mut out, 5_000);
    assert_eq!(clips.load(Ordering::Relaxed), 2);
}

#[test]
pub(super) fn a_chain_boost_overshoot_with_full_scale_input_inside_bounds_counts_clipping() {
    use crate::check_commands::CheckSettings;
    let mut control = CorrectionControl::default();
    control.set_eq(GlobalEq::default());
    control
        .check
        .set(CheckSettings {
            offset_db: 6.0,
            ..CheckSettings::default()
        })
        .expect("check");
    let runtime = control.prepare_session(RATE).expect("session");
    let mut chain = LiveChain::new(runtime);
    chain.prepare(f64::from(RATE), 512);
    let clips = control.clip_counter();
    let mut output = vec![0.0_f32; 1024];
    let input = vec![0.9_f32; 1024];
    for _ in 0..4 {
        chain.process(&input, &mut output, 512);
    }
    assert!(output.iter().all(|sample| sample.abs() <= 1.0));
    assert!(clips.load(Ordering::Relaxed) > 0);
}

#[test]
pub(super) fn a_device_owned_volume_leaves_the_chain_at_unity_and_clip_still_counts() {
    let mut control = CorrectionControl::default();
    control.set_software_volume(0.55).unwrap();
    control.set_hardware_controls(true, true);
    let runtime = control.prepare_session(RATE).expect("session");
    let mut chain = LiveChain::new(runtime);
    chain.prepare(f64::from(RATE), 512);
    let clips = control.clip_counter();
    let mut output = vec![0.0_f32; 1024];
    chain.process(&vec![1.0_f32; 1024], &mut output, 512);
    // The limiter lookahead leaves the first frames silent; the true-peak
    // limiter then holds the constant full-scale input at its -0.3 dBTP
    // target instead of passing 1.0.
    let ceiling = limiter_ceiling_gain(DEFAULT_LIMITER_CEILING_DBFS);
    let latency = chain.latency_samples() * 2;
    assert!(output[..latency].iter().all(|sample| *sample == 0.0));
    assert!(output[latency..]
        .iter()
        .all(|sample| { sample.abs() <= ceiling && sample.abs() > 0.8 }));
    assert_eq!(clips.load(Ordering::Relaxed), 1);
}

/// The Check stage on offline buffers through the whole chain.
mod check {
    use super::*;
    use crate::check_commands::{CheckDevice, CheckMix, CheckSettings};

    const RATE: u32 = 48_000;

    fn chain_with(eq: GlobalEq) -> (CorrectionControl, LiveChain) {
        let mut control = CorrectionControl::default();
        control.set_eq(eq);
        let runtime = control.prepare_session(RATE).expect("session");
        let mut chain = LiveChain::new(runtime);
        chain.prepare(f64::from(RATE), 512);
        (control, chain)
    }

    fn check(control: &mut CorrectionControl, settings: CheckSettings) {
        control.check.set(settings).expect("check");
    }

    fn mix(mix: CheckMix) -> CheckSettings {
        CheckSettings {
            mix,
            ..CheckSettings::default()
        }
    }

    fn device(id: &str) -> CheckSettings {
        CheckSettings {
            device: Some(CheckDevice::BuiltIn { id: id.to_string() }),
            ..CheckSettings::default()
        }
    }

    /// Run `blocks` blocks of 512 frames and return the last output block.
    /// `left`/`right` generate a sample from the absolute frame index.
    fn run(
        chain: &mut LiveChain,
        blocks: usize,
        left: impl Fn(usize) -> f32,
        right: impl Fn(usize) -> f32,
    ) -> Vec<f32> {
        let mut output = vec![0.0_f32; 1024];
        for block in 0..blocks {
            let mut input = vec![0.0_f32; 1024];
            for frame in 0..512 {
                let n = block * 512 + frame;
                input[frame * 2] = left(n);
                input[frame * 2 + 1] = right(n);
            }
            chain.process(&input, &mut output, 512);
        }
        output
    }

    fn sine(hz: f32, amplitude: f32) -> impl Fn(usize) -> f32 {
        move |n| amplitude * (2.0 * std::f32::consts::PI * hz * n as f32 / RATE as f32).sin()
    }

    fn channel_rms(block: &[f32], channel: usize) -> f32 {
        let sum: f32 = block.iter().skip(channel).step_by(2).map(|s| s * s).sum();
        (sum / (block.len() / 2) as f32).sqrt()
    }

    #[test]
    fn idle_check_is_bit_exact_and_returns_to_it_after_clear() {
        let (mut control, mut chain) = chain_with(GlobalEq::default());
        let left =
            |n: i64| 0.3 * (2.0 * std::f32::consts::PI * 440.0 * n as f32 / RATE as f32).sin();
        let right =
            |n: i64| 0.2 * (2.0 * std::f32::consts::PI * 660.0 * n as f32 / RATE as f32).sin();
        let latency = chain.latency_samples() as i64;
        let mut frame = 0_i64;
        let mut run_expected = |chain: &mut LiveChain, blocks: usize, verify: bool| -> Vec<f32> {
            let mut output = vec![0.0_f32; 1_024];
            for block in 0..blocks {
                let mut input = vec![0.0_f32; 1_024];
                for index in 0..512 {
                    let n = frame + (block * 512 + index) as i64;
                    input[index * 2] = left(n);
                    input[index * 2 + 1] = right(n);
                }
                chain.process(&input, &mut output, 512);
            }
            let end = frame + blocks as i64 * 512;
            let expected: Vec<f32> = (0..512)
                .flat_map(|index| {
                    let n = end - 512 + index as i64 - latency;
                    [left(n), right(n)]
                })
                .collect();
            frame = end;
            if verify {
                assert_eq!(output, expected);
            }
            output
        };

        // Fill the delay line, then the idle path is exactly the delayed
        // input apart from the fixed latency.
        run_expected(&mut chain, 1, false);
        run_expected(&mut chain, 1, false);
        run_expected(&mut chain, 1, true);
        check(
            &mut control,
            CheckSettings {
                mix: CheckMix::Mono,
                ..device("phone")
            },
        );
        let _ = run_expected(&mut chain, 11, false);
        control.check.clear();
        // Ramps are 15 ms; 10 blocks is over 100 ms.
        let _ = run_expected(&mut chain, 11, false);
        run_expected(&mut chain, 1, true);
    }

    #[test]
    fn mono_sums_both_channels_to_both_sides() {
        let (mut control, mut chain) = chain_with(GlobalEq::default());
        check(&mut control, mix(CheckMix::Mono));
        let out = run(&mut chain, 4, |_| 0.4, |_| 0.0);
        assert!(
            out.iter().all(|s| (s - 0.2).abs() < 1e-6),
            "{:?}",
            &out[..4]
        );
    }

    #[test]
    fn solo_plays_one_channel_and_silences_the_other() {
        let (mut control, mut chain) = chain_with(GlobalEq::default());
        check(&mut control, mix(CheckMix::Left));
        let out = run(&mut chain, 4, |_| 0.4, |_| 0.3);
        assert!(out
            .chunks(2)
            .all(|f| (f[0] - 0.4).abs() < 1e-6 && f[1] == 0.0));
        check(&mut control, mix(CheckMix::Right));
        let out = run(&mut chain, 4, |_| 0.4, |_| 0.3);
        assert!(out
            .chunks(2)
            .all(|f| f[0] == 0.0 && (f[1] - 0.3).abs() < 1e-6));
    }

    #[test]
    fn level_offset_attenuates_by_the_requested_db() {
        let (mut control, mut chain) = chain_with(GlobalEq::default());
        check(
            &mut control,
            CheckSettings {
                offset_db: -12.0,
                ..CheckSettings::default()
            },
        );
        let out = run(&mut chain, 4, |_| 0.5, |_| -0.5);
        let expected = 0.5 * 10.0_f32.powf(-12.0 / 20.0);
        assert!(out
            .chunks(2)
            .all(|f| (f[0] - expected).abs() < 1e-5 && (f[1] + expected).abs() < 1e-5));
    }

    #[test]
    fn device_filters_shape_the_spectrum() {
        // The phone model cuts deep bass and keeps the mids.
        let level = |hz: f32| {
            let (mut control, mut chain) = chain_with(GlobalEq::default());
            check(&mut control, device("phone"));
            channel_rms(&run(&mut chain, 40, sine(hz, 0.1), sine(hz, 0.1)), 0)
        };
        let (bass, mids) = (level(60.0), level(2_000.0));
        assert!(
            20.0 * (bass / mids).log10() < -30.0,
            "bass {bass}, mids {mids}"
        );
    }

    #[test]
    fn check_runs_after_eq() {
        // A left-only EQ boost, then mono: both outputs carry the same
        // sum. Were Check before EQ, only the left would be boosted.
        let mut eq = GlobalEq::default();
        eq.parametric.bands.push(ParametricBand {
            enabled: true,
            kind: FilterKind::Peaking,
            frequency_hz: 1_000.0,
            gain_db: 12.0,
            q: 1.0,
            channel: Channel::Left,
        });
        let (mut control, mut chain) = chain_with(eq);
        check(&mut control, mix(CheckMix::Mono));
        let out = run(&mut chain, 40, sine(1_000.0, 0.05), sine(1_000.0, 0.05));
        assert!(out.chunks(2).all(|f| f[0] == f[1]));
        // The left-only EQ (less its headroom) shaped the sum Check made.
        let unity = 0.05 / 2.0_f32.sqrt();
        let ratio = channel_rms(&out, 0) / unity;
        assert!((ratio - 1.0).abs() > 0.2, "EQ did not reach Check: {ratio}");
    }

    #[test]
    fn safety_clip_bounds_a_check_boost() {
        let (mut control, mut chain) = chain_with(GlobalEq::default());
        check(
            &mut control,
            CheckSettings {
                offset_db: 6.0,
                ..CheckSettings::default()
            },
        );
        let ceiling = limiter_ceiling_gain(DEFAULT_LIMITER_CEILING_DBFS);
        let out = run(&mut chain, 4, |_| 0.9, |_| -0.9);
        assert!(out
            .chunks(2)
            .all(|f| { f[0] > 0.8 && f[0] <= ceiling && (f[0] + f[1]).abs() < 1.0e-4 }));
    }

    #[test]
    fn switching_devices_never_steps_the_output() {
        let (mut control, mut chain) = chain_with(GlobalEq::default());
        let eq = sine(300.0, 0.2);
        let mut frame = 0;
        // Largest sample-to-sample change of the next block, phase continuous.
        let mut next_step = |chain: &mut LiveChain| {
            let offset = frame;
            frame += 512;
            let block = run(chain, 1, |n| eq(offset + n), |n| eq(offset + n));
            block
                .chunks(2)
                .zip(block.chunks(2).skip(1))
                .map(|(a, b)| (b[0] - a[0]).abs())
                .fold(0.0_f32, f32::max)
        };
        check(&mut control, device("club"));
        for _ in 0..20 {
            next_step(&mut chain);
        }
        let bound = next_step(&mut chain) * 1.5 + 0.02;
        for next in ["phone", "cube", "car"] {
            check(&mut control, device(next));
            for _ in 0..6 {
                let step = next_step(&mut chain);
                assert!(step <= bound, "{next}: step {step} > {bound}");
            }
        }
        control.check.clear();
        for _ in 0..6 {
            let step = next_step(&mut chain);
            assert!(step <= bound, "clear: step {step} > {bound}");
        }
    }

    #[test]
    fn adopting_check_changes_does_not_allocate_or_free() {
        let (mut control, mut chain) = chain_with(GlobalEq::default());
        let input = vec![0.05_f32; 1024];
        let mut output = vec![0.0_f32; 1024];
        let changes = [
            device("laptop"),
            CheckSettings {
                mix: CheckMix::Mono,
                ..device("laptop")
            },
            device("tv"),
            CheckSettings {
                offset_db: -6.0,
                ..CheckSettings::default()
            },
            CheckSettings::default(),
        ];
        for settings in changes {
            check(&mut control, settings);
            // Enough blocks to fade out, swap and fade in.
            assert_no_alloc(|| {
                for _ in 0..8 {
                    chain.process(&input, &mut output, 512);
                }
            });
        }
    }

    #[test]
    fn engine_built_for_another_rate_is_rebuilt_in_prepare() {
        let mut control = CorrectionControl::default();
        control.check.set(device("earbuds")).expect("earbuds");
        let runtime = control.prepare_session(44_100).expect("session");
        let mut chain = LiveChain::new(runtime);
        chain.prepare(96_000.0, 512);
        let rate = chain.check.engine.as_ref().map(|e| e.sample_rate());
        assert_eq!(rate, Some(96_000.0));
        assert_eq!(chain.check.wet, 1.0);
    }
}
