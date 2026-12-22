use super::*;
use crate::bank::FRACTIONAL_DELAY_HALF;
use crate::settings::{CorrectionSettings, CorrectionSource};
use nf_eq::{Channel, FilterKind, ParametricBand};

fn stage_with(gain_db: f32) -> CorrectionStage {
    let settings = CorrectionSettings {
        enabled: true,
        source: CorrectionSource::Room,
        bands: vec![ParametricBand {
            enabled: true,
            kind: FilterKind::Peaking,
            frequency_hz: 1_000.0,
            gain_db,
            q: 1.0,
            channel: Channel::Both,
        }],
        preamp_db: 0.0,
    };
    CorrectionStage::with_bank(CorrectionBank::from_settings(48_000, &settings).expect("bank"))
}

fn delay_stage(sample_rate: u32, delay_samples: f32) -> CorrectionStage {
    let bank = CorrectionBank::flat(sample_rate)
        .with_channel_delay_ms([delay_samples * 1_000.0 / sample_rate as f32, 0.0])
        .unwrap();
    CorrectionStage::with_bank(bank)
}

fn impulse_response(stage: &mut CorrectionStage, length: usize) -> Vec<f32> {
    let mut left = vec![0.0_f32; length];
    let mut right = vec![0.0_f32; length];
    left[0] = 1.0;
    stage.process_stereo(&mut left, &mut right, false);
    left
}

fn response_at(response: &[f32], frequency_hz: f64, sample_rate: f64) -> (f64, f64) {
    let w = 2.0 * std::f64::consts::PI * frequency_hz / sample_rate;
    let mut re = 0.0;
    let mut im = 0.0;
    for (index, value) in response.iter().enumerate() {
        let angle = w * index as f64;
        re += f64::from(*value) * angle.cos();
        im -= f64::from(*value) * angle.sin();
    }
    (re, im)
}

#[test]
fn zero_delay_bank_passes_through_bit_identically_at_index_zero() {
    let bank = CorrectionBank::flat(48_000);
    assert_eq!(bank.latency_samples(), 0);
    let samples_left = [0.0, 1.0, -1.0, 0.123_456_79, -0.25, 1.0e-3, 0.75];
    let samples_right = [0.5, -0.5, 0.0, 0.333_333_34, -0.875, 1.0, -1.0];
    let mut left = samples_left;
    let mut right = samples_right;
    let mut stage = CorrectionStage::with_bank(bank);
    stage.process_stereo(&mut left, &mut right, false);
    for (actual, expected) in left.iter().zip(samples_left) {
        assert_eq!(actual.to_bits(), expected.to_bits());
    }
    for (actual, expected) in right.iter().zip(samples_right) {
        assert_eq!(actual.to_bits(), expected.to_bits());
    }

    let mut stage = CorrectionStage::with_bank(bank);
    let response = impulse_response(&mut stage, 16);
    assert_eq!(response[0], 1.0);
    assert!(response[1..].iter().all(|sample| *sample == 0.0));
}

#[test]
fn impulse_delay_is_exact_and_windowed() {
    let mut stage = delay_stage(48_000, 2.5);
    let response = impulse_response(&mut stage, 128);
    // Fixed half-length bulk latency plus the requested 2.5 samples.
    let centre = FRACTIONAL_DELAY_HALF as f32 + 2.5;
    let peak = (0..response.len())
        .max_by(|a, b| response[*a].abs().total_cmp(&response[*b].abs()))
        .unwrap();
    assert!(
        (peak as f32 - centre).abs() <= 1.0,
        "impulse peak {peak}, expected near {centre}"
    );
    // Linear interpolation would leave only two non-zero taps; the sinc
    // tail carries the exact fractional delay.
    assert!(response.iter().filter(|value| value.abs() > 1.0e-4).count() > 8);
    let sum: f32 = response.iter().sum();
    assert!((sum - 1.0).abs() < 1.0e-3, "DC sum {sum}");
}

#[test]
fn fractional_delay_has_flat_magnitude_to_20_khz() {
    let sample_rate = 44_100.0_f64;
    for fraction in [0.0_f32, 0.25, 0.5, 0.75] {
        let mut stage = delay_stage(44_100, fraction);
        let response = impulse_response(&mut stage, 256);
        for frequency in (0..=400).map(|step| step as f64 * 50.0) {
            let (re, im) = response_at(&response, frequency, sample_rate);
            let db = 20.0 * (re * re + im * im).sqrt().log10();
            assert!(
                db.abs() < 0.05,
                "fraction {fraction} at {frequency} Hz: {db} dB"
            );
        }
    }
}

#[test]
fn fractional_delay_group_delay_is_exact_at_1_khz() {
    let sample_rate = 44_100.0_f64;
    let w = 2.0 * std::f64::consts::PI * 1_000.0 / sample_rate;
    for fraction in [0.0_f32, 0.25, 0.5, 0.75] {
        for whole in [0.0_f32, 3.0] {
            let requested = whole + fraction;
            let mut stage = delay_stage(44_100, requested);
            let response = impulse_response(&mut stage, 256);
            let (re, im) = response_at(&response, 1_000.0, sample_rate);
            let mut re_n = 0.0;
            let mut im_n = 0.0;
            for (index, value) in response.iter().enumerate() {
                let angle = w * index as f64;
                let value = f64::from(*value);
                re_n += index as f64 * value * angle.cos();
                im_n -= index as f64 * value * angle.sin();
            }
            let denominator = re * re + im * im;
            let measured = (re_n * re + im_n * im) / denominator;
            // Zero requested delay means a bank without speaker delay, so
            // it passes straight through with no bulk latency.
            let expected = if requested == 0.0 {
                0.0
            } else {
                FRACTIONAL_DELAY_HALF as f64 + f64::from(requested)
            };
            assert!(
                (measured - expected).abs() <= 0.01,
                "requested {requested}: group delay {measured}, expected {expected}"
            );
        }
    }
}

#[test]
fn maximum_delay_at_highest_rate_is_available() {
    let bank = CorrectionBank::flat(192_000)
        .with_channel_delay_ms([20.0, 0.0])
        .unwrap();
    let latency = bank.latency_samples();
    let mut stage = CorrectionStage::with_bank(bank);
    let mut left = vec![0.0; 4_000];
    let mut right = vec![0.0; 4_000];
    left[0] = 1.0;
    stage.process_stereo(&mut left, &mut right, false);
    let expected = 3_840 + latency;
    assert!(left[expected] > 0.9999, "centre {}", left[expected]);
    assert!(left[expected - 1].abs() < 1.0e-6);
    assert!(left[expected + 1].abs() < 1.0e-6);
    assert!(CorrectionBank::flat(48_000)
        .with_channel_delay_ms([20.1, 0.0])
        .is_err());
    assert!(CorrectionBank::flat(48_000)
        .with_channel_delay_ms([1.0, 1.0])
        .is_err());
}

#[test]
fn delay_change_crossfades() {
    let mut stage = CorrectionStage::new(48_000);
    let mut left = [0.0; 1024];
    let mut right = [0.0; 1024];
    for (i, sample) in left.iter_mut().enumerate() {
        *sample = (2.0 * std::f32::consts::PI * 997.0 * i as f32 / 48_000.0).sin();
    }
    stage.process_stereo(&mut left[..512], &mut right[..512], false);
    stage.set_bank(
        CorrectionBank::flat(48_000)
            .with_channel_delay_ms([100.0 / 48.0, 0.0])
            .unwrap(),
    );
    stage.process_stereo(&mut left[512..], &mut right[512..], false);
    assert!(left.windows(2).all(|pair| (pair[1] - pair[0]).abs() < 0.14));
}

#[test]
fn removing_delay_crossfades_without_a_step_or_nan() {
    let delayed = CorrectionBank::flat(48_000)
        .with_channel_delay_ms([100.0 / 48.0, 0.0])
        .unwrap();
    let mut stage = CorrectionStage::with_bank(delayed);
    let mut left = [0.0; 1024];
    let mut right = [0.0; 1024];
    for (i, sample) in left.iter_mut().enumerate() {
        *sample = (2.0 * std::f32::consts::PI * 997.0 * i as f32 / 48_000.0).sin();
    }
    stage.process_stereo(&mut left[..512], &mut right[..512], false);
    stage.set_bank(CorrectionBank::flat(48_000));
    stage.process_stereo(&mut left[512..], &mut right[512..], false);
    assert!(left.iter().all(|sample| sample.is_finite()));
    assert!(right.iter().all(|sample| sample.is_finite()));
    assert!(left.windows(2).all(|pair| (pair[1] - pair[0]).abs() < 0.14));
    assert!(right
        .windows(2)
        .all(|pair| (pair[1] - pair[0]).abs() < 0.14));
}

#[test]
fn rejects_non_stereo_buffers() {
    let mut stage = CorrectionStage::new(48_000);
    assert!(stage.process_interleaved(&mut [0.0; 3], false).is_err());
}

#[test]
fn non_finite_input_becomes_silence() {
    let mut stage = stage_with(6.0);
    let mut samples = [f32::NAN, f32::INFINITY, f32::NEG_INFINITY, 0.25];
    stage
        .process_interleaved(&mut samples, false)
        .expect("process");
    assert!(samples.iter().all(|sample| sample.is_finite()));
    assert_eq!(samples[0], 0.0);
    assert_eq!(samples[1], 0.0);
    assert_eq!(samples[2], 0.0);
}

#[test]
fn split_stereo_matches_interleaved_processing() {
    let settings = CorrectionSettings {
        enabled: true,
        source: CorrectionSource::Room,
        bands: vec![
            ParametricBand {
                enabled: true,
                kind: FilterKind::Peaking,
                frequency_hz: 120.0,
                gain_db: 4.0,
                q: 1.0,
                channel: Channel::Left,
            },
            ParametricBand {
                enabled: true,
                kind: FilterKind::Peaking,
                frequency_hz: 2_400.0,
                gain_db: -3.0,
                q: 1.4,
                channel: Channel::Right,
            },
        ],
        preamp_db: 0.0,
    };
    let mut interleaved_stage = CorrectionStage::with_bank(
        CorrectionBank::from_settings(48_000, &settings).expect("interleaved bank"),
    );
    let mut split_stage = CorrectionStage::with_bank(
        CorrectionBank::from_settings(48_000, &settings).expect("split bank"),
    );

    let frames = 512;
    let mut interleaved = vec![0.0_f32; frames * 2];
    for frame in 0..frames {
        let t = frame as f32 / 48_000.0;
        interleaved[frame * 2] = 0.2 * (2.0 * std::f32::consts::PI * 997.0 * t).sin();
        interleaved[frame * 2 + 1] = 0.15 * (2.0 * std::f32::consts::PI * 1_777.0 * t).sin();
    }
    let mut left = interleaved.iter().step_by(2).copied().collect::<Vec<_>>();
    let mut right = interleaved
        .iter()
        .skip(1)
        .step_by(2)
        .copied()
        .collect::<Vec<_>>();

    interleaved_stage
        .process_interleaved(&mut interleaved, false)
        .expect("interleaved");
    split_stage.process_stereo(&mut left, &mut right, false);

    for frame in 0..frames {
        assert_eq!(interleaved[frame * 2].to_bits(), left[frame].to_bits());
        assert_eq!(interleaved[frame * 2 + 1].to_bits(), right[frame].to_bits());
    }
}

pub(super) fn bank_with_bands(bands: &[(f32, f32, f32)]) -> CorrectionBank {
    let settings = CorrectionSettings {
        enabled: true,
        source: CorrectionSource::Room,
        bands: bands
            .iter()
            .map(|(frequency_hz, gain_db, q)| ParametricBand {
                enabled: true,
                kind: FilterKind::Peaking,
                frequency_hz: *frequency_hz,
                gain_db: *gain_db,
                q: *q,
                channel: Channel::Both,
            })
            .collect(),
        preamp_db: 0.0,
    };
    CorrectionBank::from_settings(48_000, &settings).expect("bank")
}

/// Largest sample-to-sample output change over a block of a running sine,
/// phase continuous across calls.
fn next_sine_block(stage: &mut CorrectionStage, frame: &mut usize) -> f32 {
    next_sine_frames(stage, frame, 1_024)
}

fn next_sine_frames(stage: &mut CorrectionStage, frame: &mut usize, frames: usize) -> f32 {
    let mut left = vec![0.0_f32; frames];
    let mut right = left.clone();
    for (index, sample) in left.iter_mut().enumerate() {
        let t = (*frame + index) as f32 / 48_000.0;
        *sample = 0.4 * (2.0 * std::f32::consts::PI * 997.0 * t).sin();
    }
    *frame += frames;
    stage.process_stereo(&mut left, &mut right, false);
    left.windows(2)
        .map(|pair| (pair[1] - pair[0]).abs())
        .fold(0.0, f32::max)
}

#[test]
fn changing_banks_crossfades_without_a_step() {
    let first = bank_with_bands(&[(80.0, 6.0, 2.0), (4_000.0, -12.0, 3.0)]);
    let second = bank_with_bands(&[(80.0, -12.0, 1.0), (4_000.0, 6.0, 6.0)]);
    let mut stage = CorrectionStage::with_bank(first);
    let mut frame = 0;
    for _ in 0..8 {
        next_sine_block(&mut stage, &mut frame);
    }
    let before = next_sine_block(&mut stage, &mut frame);
    stage.set_bank(second);
    let mut transition = 0.0_f32;
    for _ in 0..4 {
        transition = transition.max(next_sine_block(&mut stage, &mut frame));
    }
    for _ in 0..8 {
        next_sine_block(&mut stage, &mut frame);
    }
    let after = next_sine_block(&mut stage, &mut frame);
    let normal = before.max(after);
    assert!(
        transition <= normal * 1.1 + 1.0e-5,
        "bank change stepped {transition}, normal step {normal}"
    );
}

#[test]
fn a_bank_change_from_flat_fades_once_audio_runs() {
    let design = bank_with_bands(&[(997.0, -12.0, 1.0)]);
    let mut fresh = CorrectionStage::with_bank(CorrectionBank::flat(48_000));
    fresh.set_bank(design);
    assert_eq!(
        fresh.bank_mix, 1.0,
        "no audio yet, so the bank is adopted at once"
    );

    // A flat bank has no stages and so no filter state, but its signal
    // still has to fade into the new design.
    let mut stage = CorrectionStage::with_bank(CorrectionBank::flat(48_000));
    let mut frame = 0;
    next_sine_block(&mut stage, &mut frame);
    stage.set_bank(bank_with_bands(&[(997.0, -12.0, 1.0)]));
    assert_eq!(stage.bank_mix, 0.0);
}

#[test]
fn a_third_bank_during_a_fade_waits_without_a_step() {
    let first = bank_with_bands(&[(80.0, 6.0, 2.0), (4_000.0, -12.0, 3.0)]);
    let second = bank_with_bands(&[(120.0, -12.0, 1.0), (2_000.0, 6.0, 6.0)]);
    let third = bank_with_bands(&[(60.0, -12.0, 4.0), (8_000.0, 6.0, 1.0)]);
    let second_id = second.build_id();
    let third_id = third.build_id();
    let mut stage = CorrectionStage::with_bank(first);
    let mut frame = 0;
    for _ in 0..8 {
        next_sine_block(&mut stage, &mut frame);
    }
    let before = next_sine_block(&mut stage, &mut frame);
    stage.set_bank(second);
    let mut transition = 0.0_f32;
    // Less than the 10 ms fade, then the third bank arrives.
    transition = transition.max(next_sine_frames(&mut stage, &mut frame, 200));
    stage.set_bank(third);
    assert_eq!(stage.bank().build_id(), second_id);
    assert_eq!(
        stage.pending_bank.map(|bank| bank.build_id()),
        Some(third_id)
    );
    for _ in 0..2 {
        transition = transition.max(next_sine_frames(&mut stage, &mut frame, 600));
    }
    assert_eq!(stage.bank().build_id(), third_id);
    for _ in 0..8 {
        next_sine_block(&mut stage, &mut frame);
    }
    let after = next_sine_block(&mut stage, &mut frame);
    let normal = before.max(after);
    assert!(
        transition <= normal * 1.1 + 1.0e-5,
        "third bank stepped {transition}, normal step {normal}"
    );
}

#[test]
fn cascade_keeps_f64_precision_between_stages() {
    let bands: Vec<ParametricBand> = (0..16)
        .map(|index| ParametricBand {
            enabled: true,
            kind: FilterKind::Peaking,
            frequency_hz: 25.0 * 2.0_f32.powf(index as f32 * 0.55),
            gain_db: -3.0 - (index % 4) as f32,
            q: 3.0,
            channel: match index % 3 {
                0 => Channel::Left,
                1 => Channel::Right,
                _ => Channel::Both,
            },
        })
        .collect();
    let settings = CorrectionSettings {
        enabled: true,
        source: CorrectionSource::Room,
        bands: bands.clone(),
        preamp_db: 0.0,
    };
    let bank = CorrectionBank::from_settings(48_000, &settings).expect("bank");
    let latency = bank.latency_samples();
    let mut stage = CorrectionStage::with_bank(bank);
    assert_eq!(stage.bank().preamp_db(), 0.0);

    let frames = 1_024;
    let mut interleaved = vec![0.0_f32; (frames + 2 * latency) * 2];
    let mut input = vec![0.0_f32; frames * 2];
    for frame in 0..frames {
        for channel in 0..2 {
            let value = 0.05
                * ((frame as f32 * 0.013).sin() + (frame as f32 * (0.3 + channel as f32)).sin());
            input[frame * 2 + channel] = value;
            interleaved[(frame + latency) * 2 + channel] = value;
        }
    }
    stage
        .process_interleaved(&mut interleaved, false)
        .expect("process");

    let stages: Vec<_> = bands
        .iter()
        .map(|band| {
            (
                nf_eq::BiquadCoeffs::new(
                    band.kind,
                    48_000.0,
                    band.frequency_hz,
                    band.gain_db,
                    band.q,
                ),
                band.channel,
            )
        })
        .collect();
    let mut states = [
        vec![(0.0_f64, 0.0_f64); stages.len()],
        vec![(0.0_f64, 0.0_f64); stages.len()],
    ];
    for frame in 0..frames {
        for channel in 0..2 {
            let mut value = f64::from(input[frame * 2 + channel]);
            for (state, (coeffs, stage_channel)) in states[channel].iter_mut().zip(stages.iter()) {
                if stage_channel.applies_to(channel) {
                    let output = coeffs.b0 * value + state.0;
                    state.0 = coeffs.b1 * value - coeffs.a1 * output + state.1;
                    state.1 = coeffs.b2 * value - coeffs.a2 * output;
                    value = output;
                }
            }
            let expected = value as f32;
            let actual = interleaved[(frame + 2 * latency) * 2 + channel];
            assert_eq!(
                actual.to_bits(),
                expected.to_bits(),
                "frame {frame} channel {channel}"
            );
        }
    }
}

#[test]
fn subnormal_delay_input_becomes_silence() {
    let mut stage = CorrectionStage::with_bank(CorrectionBank::flat(48_000));
    let mut samples = [f32::MIN_POSITIVE / 2.0; 8];
    stage
        .process_interleaved(&mut samples, false)
        .expect("process");
    assert!(samples.iter().all(|sample| *sample == 0.0));
}

#[test]
fn rebuilding_a_similar_bank_keeps_the_bass_level() {
    // A volume step with Night on rebuilds the bank with nearly the same
    // filters. A narrow bass boost takes many cycles to build up again.
    let settings = |gain_db: f32| CorrectionSettings {
        enabled: true,
        source: CorrectionSource::Room,
        bands: vec![ParametricBand {
            enabled: true,
            kind: FilterKind::Peaking,
            frequency_hz: 40.0,
            gain_db,
            q: 4.0,
            channel: Channel::Both,
        }],
        preamp_db: -6.0,
    };
    let bank = |gain_db| CorrectionBank::from_settings(48_000, &settings(gain_db)).expect("bank");
    let mut stage = CorrectionStage::with_bank(bank(5.9));
    // Level of one 40 Hz cycle, which is 1,200 frames.
    let cycle_db = |stage: &mut CorrectionStage| {
        let mut left: Vec<f32> = (0..1_200)
            .map(|n| 0.3 * (std::f32::consts::TAU * n as f32 / 1_200.0).sin())
            .collect();
        let mut right = left.clone();
        stage.process_stereo(&mut left, &mut right, false);
        10.0 * (left.iter().map(|s| s * s).sum::<f32>() / 1_200.0).log10()
    };
    let settled = (0..80).map(|_| cycle_db(&mut stage)).last().expect("cycle");
    stage.set_bank(bank(6.0));
    let lowest = (0..40)
        .map(|_| cycle_db(&mut stage))
        .fold(f32::MAX, f32::min);
    assert!(lowest > settled - 0.3, "{lowest} dB after {settled} dB");
}
