use super::*;

pub(super) const RATE: f64 = 44_100.0;

pub(crate) fn volume(level: f32) -> (Arc<AtomicU32>, SoftwareVolume) {
    let shared = Arc::new(AtomicU32::new(level.to_bits()));
    let mut stage = SoftwareVolume::new(
        Arc::clone(&shared),
        Arc::new(AtomicBool::new(false)),
        Arc::new(AtomicBool::new(false)),
        Arc::new(AtomicBool::new(false)),
    );
    stage.prepare(RATE);
    (shared, stage)
}

pub(crate) fn block(seed: usize) -> Vec<f32> {
    (0..1024)
        .map(|i| ((seed * 1024 + i) as f32 * 0.37).sin() * 0.9)
        .collect()
}

#[test]
pub(super) fn unity_is_bit_exact_once_settled() {
    let (_, mut stage) = volume(1.0);
    for seed in 0..4 {
        let input = block(seed);
        let mut samples = input.clone();
        stage.apply(&mut samples);
        assert_eq!(samples, input);
    }
}

#[test]
pub(super) fn zero_level_is_silence_once_settled() {
    let (_, mut stage) = volume(0.0);
    for seed in 0..40 {
        let mut samples = block(seed);
        stage.apply(&mut samples);
        if seed >= 20 {
            assert!(samples.iter().all(|s| *s == 0.0), "block {seed} not silent");
        }
    }
}

#[test]
pub(super) fn never_exceeds_input_magnitude() {
    let (_, mut stage) = volume(0.6);
    for seed in 0..8 {
        let input = block(seed);
        let mut samples = input.clone();
        stage.apply(&mut samples);
        for (out, original) in samples.iter().zip(&input) {
            assert!(out.abs() <= original.abs(), "{out} > {original}");
        }
    }
}

#[test]
pub(super) fn taper_is_level_squared_when_settled() {
    let (_, mut stage) = volume(0.5);
    let mut samples = vec![1.0_f32; 16_384];
    stage.apply(&mut samples);
    assert_eq!(*samples.last().unwrap(), 0.25);
}

#[test]
pub(super) fn drop_to_zero_steps_are_bounded_by_the_smoother() {
    let (shared, mut stage) = volume(1.0);
    shared.store(0.0_f32.to_bits(), Ordering::Relaxed);
    let coeff = 1.0 - (-1.0 / (0.010 * RATE as f32)).exp();
    let mut previous = 1.0_f32;
    let mut largest = 0.0_f32;
    for _ in 0..8 {
        let mut samples = vec![1.0_f32; 512];
        stage.apply(&mut samples);
        for gain in samples {
            assert!(gain <= previous, "gain rose during a drop");
            largest = largest.max(previous - gain);
            previous = gain;
        }
    }
    assert!(largest <= coeff + 1e-6, "step {largest} exceeds {coeff}");
    assert!(largest > coeff * 0.9, "smoother too slow: step {largest}");
}

#[test]
pub(super) fn non_finite_level_passes_at_unity() {
    let (_, mut stage) = volume(f32::NAN);
    let input = block(0);
    let mut samples = input.clone();
    stage.apply(&mut samples);
    assert_eq!(samples, input);
}

#[test]
pub(super) fn mute_ramps_to_silence_without_a_step_and_restores_the_level() {
    let level = Arc::new(AtomicU32::new(1.0_f32.to_bits()));
    let muted = Arc::new(AtomicBool::new(false));
    let mut stage = SoftwareVolume::new(
        Arc::clone(&level),
        Arc::clone(&muted),
        Arc::new(AtomicBool::new(false)),
        Arc::new(AtomicBool::new(false)),
    );
    stage.prepare(RATE);
    muted.store(true, Ordering::Relaxed);
    let coeff = 1.0 - (-1.0 / (0.010 * RATE as f32)).exp();
    let mut previous = 1.0_f32;
    for _ in 0..40 {
        let mut samples = vec![1.0_f32; 512];
        stage.apply(&mut samples);
        for gain in samples {
            assert!(previous - gain <= coeff + 1e-6, "mute clicked");
            previous = gain;
        }
    }
    assert_eq!(previous, 0.0);
    muted.store(false, Ordering::Relaxed);
    let mut samples = vec![1.0_f32; 16_384];
    stage.apply(&mut samples);
    assert_eq!(*samples.last().unwrap(), 1.0);
}

#[test]
pub(super) fn device_owned_controls_bypass_the_software_level_and_mute() {
    let level = Arc::new(AtomicU32::new(0.55_f32.to_bits()));
    let muted = Arc::new(AtomicBool::new(true));
    let hardware_volume = Arc::new(AtomicBool::new(true));
    let hardware_mute = Arc::new(AtomicBool::new(true));
    let mut stage = SoftwareVolume::new(
        Arc::clone(&level),
        Arc::clone(&muted),
        Arc::clone(&hardware_volume),
        Arc::clone(&hardware_mute),
    );
    // The device owns volume and mute: unity, whatever was saved.
    stage.prepare(RATE);
    let mut samples = vec![0.5_f32; 8];
    stage.apply(&mut samples);
    assert!(samples.iter().all(|sample| *sample == 0.5));

    // The device owns volume but not mute: the software mute applies.
    hardware_mute.store(false, Ordering::Relaxed);
    stage.prepare(RATE);
    let mut samples = vec![0.5_f32; 8];
    stage.apply(&mut samples);
    assert!(samples.iter().all(|sample| *sample == 0.0));

    // A software-only output: the saved level applies as level squared.
    muted.store(false, Ordering::Relaxed);
    hardware_volume.store(false, Ordering::Relaxed);
    stage.prepare(RATE);
    let mut samples = vec![1.0_f32; 8];
    stage.apply(&mut samples);
    assert!(samples.iter().all(|sample| (*sample - 0.3025).abs() < 1e-6));
}
