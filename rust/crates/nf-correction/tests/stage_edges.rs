//! The live correction stage through the public API: bank adoption rules
//! (identical, pending and newer banks), reset, headroom ramping, and the
//! output guards that keep the stage finite and silent when it should be.

use nf_correction::{
    CorrectionBank, CorrectionSettings, CorrectionStage, MAX_SAMPLE_RATE, MIN_SAMPLE_RATE,
};
use nf_eq::{Channel, FilterKind, ParametricBand};

const RATE: u32 = 48_000;

fn peaking(frequency_hz: f32, gain_db: f32, q: f32) -> ParametricBand {
    ParametricBand {
        enabled: true,
        kind: FilterKind::Peaking,
        frequency_hz,
        gain_db,
        q,
        channel: Channel::Both,
    }
}

fn bank(bands: Vec<ParametricBand>) -> CorrectionBank {
    CorrectionBank::from_settings(
        RATE,
        &CorrectionSettings {
            bands,
            ..CorrectionSettings::default()
        },
    )
    .expect("bank")
}

fn stereo_sine(frames: usize, frequency_hz: f32) -> Vec<f32> {
    (0..frames)
        .flat_map(|frame| {
            let value =
                (2.0 * std::f32::consts::PI * frequency_hz * frame as f32 / RATE as f32).sin();
            [value, value]
        })
        .collect()
}

fn run(stage: &mut CorrectionStage, input: &[f32]) -> Vec<f32> {
    let mut buffer = input.to_vec();
    stage
        .process_interleaved(&mut buffer, false)
        .expect("stereo");
    buffer
}

fn impulse(frames: usize) -> Vec<f32> {
    let mut buffer = vec![0.0_f32; frames * 2];
    buffer[0] = 1.0;
    buffer[1] = 1.0;
    buffer
}

#[test]
fn new_stage_clamps_its_sample_rate_to_the_supported_range() {
    assert_eq!(CorrectionStage::new(1).sample_rate(), MIN_SAMPLE_RATE);
    assert_eq!(
        CorrectionStage::new(u32::MAX).sample_rate(),
        MAX_SAMPLE_RATE
    );
    assert_eq!(CorrectionStage::new(RATE).sample_rate(), RATE);
}

#[test]
fn with_bank_exposes_the_bank_it_was_given() {
    let compiled = bank(vec![peaking(1_000.0, 3.0, 1.0)]);
    let stage = CorrectionStage::with_bank(compiled);
    assert_eq!(stage.bank().build_id(), compiled.build_id());
    assert_eq!(stage.sample_rate(), RATE);
}

#[test]
fn republishing_the_current_bank_does_not_start_a_fade() {
    let first = bank(vec![peaking(800.0, 4.0, 2.0)]);
    let input = stereo_sine(512, 800.0);

    let mut touched = CorrectionStage::with_bank(first);
    let mut untouched = CorrectionStage::with_bank(first);
    run(&mut touched, &input);
    run(&mut untouched, &input);

    touched.set_bank(first);
    assert_eq!(run(&mut touched, &input), run(&mut untouched, &input));
}

#[test]
fn a_duplicate_pending_bank_is_ignored() {
    let a = bank(vec![peaking(300.0, 3.0, 1.0)]);
    let b = bank(vec![peaking(1_200.0, -3.0, 1.0)]);
    let c = bank(vec![peaking(5_000.0, 5.0, 1.5)]);
    let input = stereo_sine(4_096, 1_000.0);

    // Second stage publishes C twice while B is still fading in. The first
    // stage publishes it once. Both must produce the same audio.
    let mut once = CorrectionStage::with_bank(a);
    let mut twice = CorrectionStage::with_bank(a);
    run(&mut once, &input[..1_024]);
    run(&mut twice, &input[..1_024]);
    once.set_bank(b);
    twice.set_bank(b);
    once.set_bank(c);
    twice.set_bank(c);
    twice.set_bank(c);
    assert_eq!(run(&mut once, &input), run(&mut twice, &input));
}

#[test]
fn set_bank_if_newer_only_adopts_a_different_build() {
    let a = bank(vec![peaking(400.0, 2.0, 1.0)]);
    let b = bank(vec![peaking(2_000.0, 2.0, 1.0)]);
    let mut stage = CorrectionStage::with_bank(a);

    stage.set_bank_if_newer(a);
    assert_eq!(stage.bank().build_id(), a.build_id());

    // A not-yet-running stage adopts a new bank at once.
    stage.set_bank_if_newer(b);
    assert_eq!(stage.bank().build_id(), b.build_id());
}

#[test]
fn reset_clears_filter_memory_but_keeps_the_bank() {
    let compiled = bank(vec![peaking(1_000.0, 6.0, 1.0)]);
    let mut stage = CorrectionStage::with_bank(compiled);
    run(&mut stage, &stereo_sine(2_048, 1_000.0));

    stage.reset();
    assert_eq!(stage.bank().build_id(), compiled.build_id());
    let mut fresh = CorrectionStage::with_bank(compiled);
    assert_eq!(
        run(&mut stage, &impulse(256)),
        run(&mut fresh, &impulse(256))
    );
}

#[test]
fn reset_during_a_bank_fade_drops_the_fade() {
    let a = bank(vec![peaking(300.0, 3.0, 1.0)]);
    let b = bank(vec![peaking(3_000.0, -4.0, 1.0)]);
    let mut stage = CorrectionStage::with_bank(a);
    run(&mut stage, &stereo_sine(1_024, 300.0));
    stage.set_bank(b);
    run(&mut stage, &stereo_sine(32, 300.0));

    stage.reset();
    let mut fresh = CorrectionStage::with_bank(b);
    assert_eq!(
        run(&mut stage, &impulse(512)),
        run(&mut fresh, &impulse(512))
    );
}

#[test]
fn a_bank_change_settles_on_the_new_steady_state() {
    let a = bank(vec![peaking(200.0, 6.0, 1.0)]);
    let b = bank(vec![peaking(200.0, -6.0, 1.0)]);
    let mut stage = CorrectionStage::with_bank(a);
    run(&mut stage, &vec![0.5_f32; 2_048]);
    stage.set_bank(b);
    // One second is far longer than the 10 ms fade and the filter settle time.
    let settled = run(&mut stage, &vec![0.5_f32; RATE as usize * 2]);

    let mut reference = CorrectionStage::with_bank(b);
    let expected = run(&mut reference, &vec![0.5_f32; RATE as usize * 2]);
    let last = settled.len() - 2;
    assert!((settled[last] - expected[last]).abs() < 1e-4);
    assert!((settled[last + 1] - expected[last + 1]).abs() < 1e-4);
}

#[test]
fn headroom_gain_ramps_up_from_the_snapped_value() {
    let flat = CorrectionBank::flat(RATE);
    let mut stage = CorrectionStage::with_bank(flat);
    stage.snap_headroom(-6.0, -6.0);

    let mut buffer = vec![0.5_f32; 2 * 2_048];
    stage
        .process_interleaved_with_headroom(&mut buffer, false, 0.0, 0.0)
        .expect("stereo");
    let first = buffer[0];
    let last = buffer[buffer.len() - 2];
    assert!(first < 0.5 * 0.6, "starts near -6 dB: {first}");
    assert!((last - 0.5).abs() < 1e-3, "ramps to unity: {last}");
    // The ramp only moves up, so no sample is quieter than the one before.
    for pair in buffer.as_chunks::<2>().0.windows(2) {
        assert!(pair[1][0] >= pair[0][0] - 1e-6);
    }
}

#[test]
fn headroom_gain_ramps_down_toward_a_quieter_target() {
    let mut stage = CorrectionStage::with_bank(CorrectionBank::flat(RATE));
    let mut buffer = vec![0.5_f32; 2 * 2_048];
    stage
        .process_interleaved_with_headroom(&mut buffer, false, -6.0, -6.0)
        .expect("stereo");
    let last = buffer[buffer.len() - 2];
    assert!(
        (last - 0.5 * 10f32.powf(-6.0 / 20.0)).abs() < 1e-3,
        "{last}"
    );
}

#[test]
fn a_non_finite_headroom_is_treated_as_unity() {
    let compiled = bank(vec![peaking(1_000.0, 3.0, 1.0)]);
    let input = stereo_sine(1_024, 1_000.0);

    let mut plain = CorrectionStage::with_bank(compiled);
    let mut nan = CorrectionStage::with_bank(compiled);
    let expected = run(&mut plain, &input);
    let mut buffer = input.clone();
    nan.process_interleaved_with_headroom(&mut buffer, false, f32::NAN, f32::NAN)
        .expect("stereo");
    assert_eq!(buffer, expected);
}

#[test]
fn process_stereo_stops_at_the_shorter_channel() {
    // A -6 dB preamp makes processed samples differ from untouched ones.
    let attenuated = CorrectionBank::from_settings(
        RATE,
        &CorrectionSettings {
            preamp_db: -6.0,
            ..CorrectionSettings::default()
        },
    )
    .expect("bank");
    let mut stage = CorrectionStage::with_bank(attenuated);
    let mut left = vec![0.25_f32; 10];
    let mut right = vec![0.25_f32; 6];
    stage.process_stereo(&mut left, &mut right, false);
    assert!(left[..6].iter().all(|value| *value < 0.25));
    assert!(left[6..].iter().all(|value| *value == 0.25));
}

#[test]
fn an_output_too_quiet_for_f32_is_flushed_to_silence() {
    // -20 dB preamp: 1e-37 becomes 1e-38, which is subnormal in f32.
    let quiet = CorrectionBank::from_settings(
        RATE,
        &CorrectionSettings {
            preamp_db: -20.0,
            ..CorrectionSettings::default()
        },
    )
    .expect("bank");
    let mut stage = CorrectionStage::with_bank(quiet);
    let mut buffer = vec![1.0e-37_f32, 1.0e-37, 1.0e-30, 1.0e-30];
    stage
        .process_interleaved(&mut buffer, false)
        .expect("stereo");
    assert_eq!(buffer[0], 0.0);
    assert_eq!(buffer[1], 0.0);
    assert!(buffer[2] > 0.0 && buffer[2] < 1.0e-30);
}

#[test]
fn a_ringing_cascade_decays_to_exact_silence_with_finite_output() {
    // A very broad +6 dB peak decays within a few hundred samples, so the
    // recursive state passes through the subnormal range and is flushed.
    let ringing = bank(vec![peaking(12_000.0, 6.0, 0.1)]);
    let mut stage = CorrectionStage::with_bank(ringing);
    let mut buffer = impulse(8_192);
    stage
        .process_interleaved(&mut buffer, false)
        .expect("stereo");
    assert!(buffer.iter().all(|value| value.is_finite()));
    let tail = &buffer[buffer.len() - 64..];
    assert!(tail.iter().all(|value| *value == 0.0), "tail {tail:?}");
}
