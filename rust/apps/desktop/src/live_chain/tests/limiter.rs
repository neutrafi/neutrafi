use super::*;

pub(super) fn oversampled_peak_4x(signal: &[f32]) -> f32 {
    let frames = signal.len() / 2;
    let mut peak = 0.0_f32;
    for phase in 0..LIMITER_DETECT_PHASES {
        let taps = detector_taps(phase as f64 / LIMITER_DETECT_PHASES as f64);
        for frame in 0..frames {
            let mut sum = 0.0_f64;
            for (tap_index, tap) in taps.iter().enumerate() {
                if frame >= tap_index {
                    sum += f64::from(*tap) * f64::from(signal[(frame - tap_index) * 2]);
                }
            }
            peak = peak.max(sum.abs() as f32);
        }
    }
    peak
}

#[test]
pub(super) fn limiter_ceiling_clamps_and_falls_back() {
    assert_eq!(sanitize_limiter_ceiling_dbfs(-0.3), -0.3);
    assert_eq!(sanitize_limiter_ceiling_dbfs(0.0), 0.0);
    assert_eq!(sanitize_limiter_ceiling_dbfs(-20.0), -12.0);
    assert_eq!(sanitize_limiter_ceiling_dbfs(2.0), 0.0);
    assert_eq!(sanitize_limiter_ceiling_dbfs(f32::NAN), -0.3);
    assert_eq!(sanitize_limiter_ceiling_dbfs(f32::INFINITY), -0.3);
    assert_eq!(limiter_ceiling_gain(0.0), 1.0);
    assert!((limiter_ceiling_gain(-0.3) - 0.966_051).abs() < 1e-6);
}

#[test]
pub(super) fn live_chain_limiter_follows_the_shared_ceiling() {
    let mut control = CorrectionControl::default();
    let ceiling = control.limiter_ceiling_flag();
    let runtime = control.prepare_session(RATE).expect("session");
    let mut chain = LiveChain::new(runtime);
    chain.prepare(f64::from(RATE), 512);
    assert_eq!(
        f32::from_bits(ceiling.load(Ordering::Relaxed)),
        DEFAULT_LIMITER_CEILING_DBFS
    );
    ceiling.store((-6.0_f32).to_bits(), Ordering::Relaxed);
    let mut output = vec![0.0_f32; 1024];
    for _ in 0..4 {
        chain.process(&vec![1.0_f32; 1024], &mut output, 512);
    }
    let limit = limiter_ceiling_gain(-6.0);
    assert!(output
        .iter()
        .all(|sample| sample.is_finite() && sample.abs() <= limit + 1e-6));
    assert!(output.iter().any(|sample| sample.abs() > limit * 0.9));
}

#[test]
pub(super) fn latency_reports_correction_delay_and_limiter_lookahead() {
    assert_eq!(chain_latency_samples(44_100.0, 0), 66);
    assert_eq!(chain_latency_samples(44_100.0, 24), 24 + 66);
    assert_eq!(chain_latency_samples(48_000.0, 0), 72);
    assert_eq!(chain_latency_samples(48_000.0, 24), 24 + 72);

    let (mut control, mut chain) = setup(GlobalEq::default());
    assert_eq!(chain.latency_samples(), 66);
    control.set_channel_delay([1.0, 0.0]).expect("delay");
    let input = vec![0.0_f32; 1024];
    let mut output = vec![0.0_f32; 1024];
    chain.process(&input, &mut output, 512);
    assert_eq!(chain.latency_samples(), 24 + 66);
}

#[test]
pub(super) fn limiter_is_bit_identical_below_the_ceiling_apart_from_lookahead() {
    for ceiling_dbfs in [0.0_f32, -0.3] {
        let mut limiter = TruePeakLimiter::new(48_000.0);
        limiter.set_ceiling_dbfs(ceiling_dbfs);
        let lookahead = limiter.lookahead_samples();
        let mut input = Vec::new();
        for frame in 0..1_024 {
            let left = (frame as f32 * 0.13).sin() * 0.8;
            let right = (frame as f32 * 0.31).cos() * 0.8;
            input.extend_from_slice(&[left, right]);
        }
        let mut output = input.clone();
        limiter.process(&mut output);
        assert_eq!(limiter.gain, 1.0);
        assert!(output[..lookahead * 2].iter().all(|sample| *sample == 0.0));
        for (delayed, original) in output[lookahead * 2..].iter().zip(input.iter()) {
            assert_eq!(delayed.to_bits(), original.to_bits());
        }
    }
}

#[test]
pub(super) fn limiter_catches_a_smaller_peak_just_before_a_larger_one() {
    // The larger peak arrives while the gain is still ramping toward the
    // smaller one's requirement, with a shallower slope of its own.
    for ceiling_dbfs in [0.0_f32, -0.3] {
        let ceiling = limiter_ceiling_gain(ceiling_dbfs);
        let mut limiter = TruePeakLimiter::new(48_000.0);
        limiter.set_ceiling_dbfs(ceiling_dbfs);
        let lookahead = limiter.lookahead_samples();
        let mut samples = vec![0.0_f32; 4_000 * 2];
        for (frame, amplitude) in [(1_000, 1.2_f32), (1_060, 1.25)] {
            samples[frame * 2] = amplitude;
            samples[frame * 2 + 1] = amplitude;
        }
        limiter.process(&mut samples);
        for frame in [1_000, 1_060] {
            let out = samples[(frame + lookahead) * 2].abs();
            assert!(
                out <= ceiling,
                "peak at frame {frame} came out at {out}, ceiling {ceiling} ({ceiling_dbfs} dBTP)"
            );
        }
        assert!(samples.iter().all(|sample| sample.abs() <= ceiling));
    }
}

#[test]
pub(super) fn true_peak_limiter_holds_inter_sample_overs_below_the_ceiling() {
    const RATE: f32 = 48_000.0;
    let frames = 4_000;
    let mut signal = Vec::with_capacity(frames * 2);
    for frame in 0..frames {
        let phase = std::f32::consts::FRAC_PI_2 * frame as f32 + std::f32::consts::FRAC_PI_4;
        let value = phase.sin();
        signal.extend_from_slice(&[value, value]);
    }
    let input_peak = oversampled_peak_4x(&signal);
    assert!(
        input_peak > 0.99,
        "fs/4 at 45 degrees really overshoots: {input_peak}"
    );
    for ceiling_dbfs in [0.0_f32, -0.3] {
        let ceiling = limiter_ceiling_gain(ceiling_dbfs);
        let mut limiter = TruePeakLimiter::new(f64::from(RATE));
        limiter.set_ceiling_dbfs(ceiling_dbfs);
        let mut limited = signal.clone();
        limiter.process(&mut limited);
        let output_peak = oversampled_peak_4x(&limited);
        eprintln!(
                "true peak fs/4 45 deg: in {input_peak} out {output_peak} ceiling {ceiling} ({ceiling_dbfs} dBTP)"
            );
        assert!(
            output_peak <= ceiling,
            "true peak {output_peak} above ceiling {ceiling} ({ceiling_dbfs} dBTP)"
        );
    }
}

#[test]
pub(super) fn limiter_bounds_a_two_times_sine_with_low_distortion() {
    const RATE: f32 = 48_000.0;
    let frames = RATE as usize;
    let mut signal = Vec::with_capacity(frames * 2);
    for frame in 0..frames {
        let t = frame as f32 / RATE;
        let value = 2.0 * (2.0 * std::f32::consts::PI * 1_000.0 * t).sin();
        signal.extend_from_slice(&[value, value]);
    }
    let mut limiter = TruePeakLimiter::new(f64::from(RATE));
    let ceiling = limiter_ceiling_gain(DEFAULT_LIMITER_CEILING_DBFS);
    let lookahead = limiter.lookahead_samples();
    let mut limited = signal.clone();
    limiter.process(&mut limited);
    let (max_index, max_sample) =
        limited
            .iter()
            .enumerate()
            .fold((0, 0.0_f32), |(index, max), (at, sample)| {
                if sample.abs() > max {
                    (at, sample.abs())
                } else {
                    (index, max)
                }
            });
    eprintln!(
        "max limited sample {max_sample} at {max_index} ceiling {ceiling} \
             ({DEFAULT_LIMITER_CEILING_DBFS} dBTP)"
    );
    assert!(limited.iter().all(|sample| sample.abs() <= ceiling));

    let clipped: Vec<f32> = signal
        .iter()
        .map(|sample| sample.clamp(-1.0, 1.0))
        .collect();
    let start = (RATE * 0.05) as usize + lookahead;
    let count = frames - start;
    let harmonic = |samples: &[f32], frequency: f64| -> f64 {
        let mut real = 0.0;
        let mut imaginary = 0.0;
        for index in 0..count {
            let time = (start + index) as f64 / RATE as f64;
            let angle = 2.0 * std::f64::consts::PI * frequency * time;
            let value = samples[(start + index) * 2] as f64;
            real += value * angle.cos();
            imaginary += value * angle.sin();
        }
        2.0 * (real * real + imaginary * imaginary).sqrt() / count as f64
    };
    let thd = |samples: &[f32]| -> f64 {
        let fundamental = harmonic(samples, 1_000.0);
        let mut power = 0.0;
        for multiple in 2..=10 {
            let amplitude = harmonic(samples, 1_000.0 * multiple as f64);
            power += amplitude * amplitude;
        }
        power.sqrt() / fundamental
    };
    let limited_thd = thd(&limited);
    let clipped_thd = thd(&clipped);
    eprintln!(
        "limiter THD 1 kHz +6 dB: {limited_thd:.6} ({:.3}%)",
        100.0 * limited_thd
    );
    assert!(limited_thd < 0.01, "limited THD {limited_thd}");
    assert!(
        clipped_thd > 0.2,
        "hard clip THD {clipped_thd} proves the difference"
    );
}

#[test]
pub(super) fn limiter_uses_the_same_gain_for_both_channels() {
    let mut limiter = TruePeakLimiter::new(48_000.0);
    let ceiling = limiter_ceiling_gain(DEFAULT_LIMITER_CEILING_DBFS);
    let lookahead = limiter.lookahead_samples();
    let mut input = Vec::new();
    for _ in 0..512 {
        input.extend_from_slice(&[2.0_f32, 0.5_f32]);
    }
    let mut output = input.clone();
    limiter.process(&mut output);
    for frame in output.chunks(2).skip(lookahead) {
        assert!((frame[0] - frame[1] * 4.0).abs() < 1e-4);
        assert!(frame[0].abs() <= ceiling + 1e-6 && frame[1].abs() <= ceiling + 1e-6);
    }
}

#[test]
pub(super) fn limiter_releases_to_unity_after_a_burst() {
    let mut limiter = TruePeakLimiter::new(48_000.0);
    let mut burst = vec![1.2_f32; 480 * 2];
    limiter.process(&mut burst);
    assert!(limiter.gain < 1.0, "burst gain {}", limiter.gain);
    let mut silence = vec![0.0_f32; 48_000 * 2];
    limiter.process(&mut silence);
    assert_eq!(limiter.gain, 1.0);
}

#[test]
pub(super) fn limiter_attack_is_smooth_over_the_lookahead() {
    let mut limiter = TruePeakLimiter::new(48_000.0);
    let mut input = Vec::new();
    for frame in 0..2_048 {
        let value = 2.0 * (2.0 * std::f32::consts::PI * 1_000.0 * frame as f32 / 48_000.0).sin();
        input.extend_from_slice(&[value, value]);
    }
    let mut output = input.clone();
    limiter.process(&mut output);
    let max_step = output
        .chunks(2)
        .skip(limiter.lookahead_samples())
        .zip(output.chunks(2).skip(limiter.lookahead_samples() + 1))
        .map(|(a, b)| (b[0] - a[0]).abs())
        .fold(0.0_f32, f32::max);
    let normal_step = 2.0 * 2.0 * std::f32::consts::PI * 1_000.0 / 48_000.0;
    assert!(
        max_step < normal_step * 1.05,
        "limiter attack stepped {max_step}, sine {normal_step}"
    );
}

#[test]
pub(super) fn limiter_turns_non_finite_samples_into_silence() {
    let mut limiter = TruePeakLimiter::new(48_000.0);
    let mut input = vec![
        f32::NAN,
        f32::INFINITY,
        f32::NEG_INFINITY,
        f32::MIN_POSITIVE / 2.0,
        f32::NAN,
        f32::INFINITY,
        -f32::INFINITY,
        0.0,
    ];
    limiter.process(&mut input);
    let lookahead = limiter.lookahead_samples();
    let mut tail = vec![0.0_f32; lookahead * 2];
    limiter.process(&mut tail);
    assert!(input.iter().all(|sample| *sample == 0.0));
    assert!(tail.iter().all(|sample| *sample == 0.0));
}
