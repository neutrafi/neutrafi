//! Switched off or bypassed, the track sounds untouched: every sample is the
//! input, delayed by the reported latency, with no correction, target, EQ or
//! level change. Every change in and out of that state fades.

use super::*;

const RATE: u32 = 48_000;

/// The two ways to ask for the original sound, with every other control moved
/// away from its default.
fn untouched_settings() -> [MonitorSettings; 2] {
    let busy = MonitorSettings {
        output_trim_db: -9.0,
        preamp_db: 4.0,
        dry_wet: 0.5,
        mono: true,
        solo: SoloMode::Left,
        ..MonitorSettings::default()
    };
    [
        MonitorSettings {
            bypass: true,
            ..busy
        },
        MonitorSettings {
            correction_enabled: false,
            ..busy
        },
    ]
}

/// A profile as the worker publishes one: correction, target and user EQ, and
/// optionally a speaker delay, which is what adds latency.
fn profile_banks(delay_ms: [f32; 2]) -> BankSet {
    let banks = merged_banks(RATE, CORRECTION_DB, &graphic_eq(EQ_DB));
    let correction = banks
        .correction
        .with_channel_delay_ms(delay_ms)
        .expect("valid delay");
    BankSet::new(correction, banks.eq)
}

/// Sound that no filter leaves alone, different on each channel.
fn noise(frames: usize, seed: u32) -> Vec<f32> {
    let mut state = seed;
    (0..frames)
        .map(|_| {
            state = state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            (state >> 8) as f32 / (1 << 24) as f32 - 0.5
        })
        .collect()
}

/// Run `left`/`right` through the processor in blocks of `block` frames.
fn run(
    processor: &mut MonitorProcessor,
    left: &mut [f32],
    right: &mut [f32],
    block: usize,
    settings: &MonitorSettings,
) {
    for (left, right) in left.chunks_mut(block).zip(right.chunks_mut(block)) {
        processor.process_block(left, right, settings);
    }
}

#[test]
fn off_and_bypassed_play_the_input_delayed_by_the_reported_latency() {
    for delay_ms in [[0.0, 0.0], [1.25, 0.0], [0.0, 3.0]] {
        for settings in untouched_settings() {
            for block in [1, 7, 64, 512] {
                let mut processor = MonitorProcessor::new(RATE);
                processor.set_banks(profile_banks(delay_ms));
                let latency = processor.latency_samples() as usize;
                assert_eq!(latency > 0, delay_ms != [0.0, 0.0]);

                let (mut left, mut right) = (noise(2_048, 1), noise(2_048, 2));
                // Values a filter would clean up must pass as they are.
                left[700] = f32::MIN_POSITIVE / 2.0;
                right[700] = -0.0;
                left[701] = 3.5;
                let (input_left, input_right) = (left.clone(), right.clone());
                run(&mut processor, &mut left, &mut right, block, &settings);

                let frames = left.len() - latency;
                assert_eq!(bits(&left[latency..]), bits(&input_left[..frames]));
                assert_eq!(bits(&right[latency..]), bits(&input_right[..frames]));
                assert!(left[..latency].iter().all(|sample| *sample == 0.0));
            }
        }
    }
}

#[test]
fn bypass_becomes_exact_once_its_fade_ends() {
    let fade = (RATE as f32 * BYPASS_CROSSFADE_MS / 1_000.0) as usize;
    for delay_ms in [[0.0, 0.0], [1.25, 0.0]] {
        for settings in untouched_settings() {
            let mut processor = MonitorProcessor::new(RATE);
            processor.set_banks(profile_banks(delay_ms));
            let latency = processor.latency_samples() as usize;
            let (mut left, mut right) = (noise(4_096, 3), noise(4_096, 4));
            let (input_left, input_right) = (left.clone(), right.clone());
            let on = MonitorSettings::default();
            processor.process_block(&mut left[..1_000], &mut right[..1_000], &on);
            processor.process_block(&mut left[1_000..], &mut right[1_000..], &settings);

            let exact = 1_000 + fade;
            let end = left.len();
            assert_eq!(
                bits(&left[exact..]),
                bits(&input_left[exact - latency..end - latency])
            );
            assert_eq!(
                bits(&right[exact..]),
                bits(&input_right[exact - latency..end - latency])
            );
        }
    }
}

#[test]
fn switching_a_profile_off_and_on_never_steps() {
    // 200 Hz, so an ordinary step is small and a click stands out.
    let sine =
        |frame: usize| 0.4 * (std::f32::consts::TAU * 200.0 * frame as f32 / RATE as f32).sin();
    let ordinary = 0.4 * std::f32::consts::TAU * 200.0 / RATE as f32;
    let on = MonitorSettings::default();
    let bypassed = MonitorSettings { bypass: true, ..on };
    let switched_off = MonitorSettings {
        correction_enabled: false,
        ..on
    };
    for delay_ms in [[0.0, 0.0], [10.0, 0.0]] {
        // The last one also moves every level control, as a host preset does.
        for off in [bypassed, switched_off, untouched_settings()[0]] {
            let mut processor = MonitorProcessor::new(RATE);
            processor.set_banks(profile_banks(delay_ms));
            let mut frame = 0;
            let mut previous = [0.0_f32; 2];
            let mut worst = 0.0_f32;
            // Long and short stays on each side, also shorter than the fade.
            for (index, frames) in [4_800, 4_800, 4_800, 200, 300, 4_800, 4_800]
                .into_iter()
                .enumerate()
            {
                let mut left: Vec<f32> = (frame..frame + frames).map(sine).collect();
                let mut right = left.clone();
                frame += frames;
                let settings = if index % 2 == 1 { &off } else { &on };
                processor.process_block(&mut left, &mut right, settings);
                for (left, right) in left.iter().zip(&right) {
                    if index > 0 {
                        worst = worst
                            .max((left - previous[0]).abs())
                            .max((right - previous[1]).abs());
                    }
                    previous = [*left, *right];
                }
            }
            // The fade adds at most the full swing over its 480 samples.
            let limit = ordinary * 2.0 + 0.8 / 480.0;
            assert!(
                worst <= limit,
                "delay {delay_ms:?}: a step of {worst}, limit {limit}"
            );
        }
    }
}

#[test]
fn coming_back_from_bypass_has_no_gap_with_a_speaker_delay() {
    // The delay line has to stay filled while bypassed, or the delayed speaker
    // comes back up to 20 ms late.
    let mut processor = MonitorProcessor::new(RATE);
    processor.set_banks(profile_banks([20.0, 0.0]));
    let mut left = vec![0.5_f32; 4_800];
    let mut right = left.clone();
    let on = MonitorSettings::default();
    processor.process_block(&mut left, &mut right, &on);
    let settled = left[4_799];
    left.fill(0.5);
    right.fill(0.5);
    processor.process_block(&mut left, &mut right, &untouched_settings()[0]);
    left.fill(0.5);
    right.fill(0.5);
    processor.process_block(&mut left, &mut right, &on);
    let lowest = left.iter().copied().fold(f32::MAX, f32::min);
    assert!(
        lowest >= settled.min(0.5) - 1e-3,
        "the delayed speaker dropped to {lowest}, settled level {settled}"
    );
}

#[test]
fn a_latency_change_while_bypassed_fades_to_the_new_delay() {
    let mut processor = MonitorProcessor::new(RATE);
    processor.set_banks(profile_banks([0.0, 0.0]));
    let settings = untouched_settings()[0];
    let input: Vec<f32> = (0..4_096)
        .map(|frame| 0.4 * (std::f32::consts::TAU * 200.0 * frame as f32 / RATE as f32).sin())
        .collect();
    let (mut left, mut right) = (input.clone(), input.clone());
    processor.process_block(&mut left[..1_000], &mut right[..1_000], &settings);
    processor.set_banks(profile_banks([1.0, 0.0]));
    let latency = processor.latency_samples() as usize;
    assert!(latency > 0);
    processor.process_block(&mut left[1_000..], &mut right[1_000..], &settings);

    let worst = left
        .windows(2)
        .map(|pair| (pair[1] - pair[0]).abs())
        .fold(0.0, f32::max);
    assert!(worst < 0.02, "the new delay came in with a step of {worst}");
    assert_eq!(
        bits(&left[2_000..]),
        bits(&input[2_000 - latency..4_096 - latency])
    );
    assert_eq!(
        bits(&right[2_000..]),
        bits(&input[2_000 - latency..4_096 - latency])
    );
}
