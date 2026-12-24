mod processed_mic;
mod status;
use super::fake::{FakeBackend, FakeBehavior, FakeHook};
use super::*;
use nf_room::sweep::SweepSpec;
use std::sync::atomic::Ordering;
use std::sync::Arc;
use std::time::Duration;

fn test_config() -> MeasureConfig {
    MeasureConfig {
        output_uid: "output-uid".to_string(),
        output_channel: 1,
        input_uid: "input-uid".to_string(),
        input_channel: 0,
        loopback_channel: Some(1),
        sample_rate: 48_000,
        sweep_spec: SweepSpec {
            duration_s: 0.2,
            fade_s: 0.002,
            ..SweepSpec::default()
        },
        level_dbfs: -20.0,
        repeats: 2,
        pre_roll_s: 0.1,
        tail_s: 0.1,
        gap_s: 0.05,
    }
}

fn options(backend: FakeBackend, hook: Arc<FakeHook>) -> SessionOptions {
    SessionOptions::new()
        .with_backend(Box::new(backend))
        .with_hook(hook)
}

#[test]
fn config_rejects_bad_rates_levels_channels_and_lengths() {
    test_config().validate().unwrap();
    let mut bad = test_config();
    bad.sample_rate = 12_345;
    assert!(bad.validate().is_err());
    let mut bad = test_config();
    bad.output_uid.clear();
    assert!(bad.validate().is_err());
    let mut bad = test_config();
    bad.level_dbfs = 6.0;
    assert!(bad.validate().is_err());
    let mut bad = test_config();
    bad.repeats = 0;
    assert!(bad.validate().is_err());
    let mut bad = test_config();
    bad.loopback_channel = Some(bad.input_channel);
    assert!(bad.validate().is_err());
    let mut bad = test_config();
    bad.sweep_spec.sample_rate = 44_100;
    assert!(bad.validate().is_err());
    let mut bad = test_config();
    bad.pre_roll_s = -1.0;
    assert!(bad.validate().is_err());
}

#[test]
fn successful_session_returns_ir_and_zero_drift() {
    let hook = Arc::new(FakeHook::new());
    let session = MeasurementSession::start_with(
        test_config(),
        options(
            FakeBackend::new(FakeBehavior::Success {
                delay: 480,
                gain: 1.0,
            }),
            Arc::clone(&hook),
        ),
    )
    .unwrap();
    let result = session.wait().unwrap();
    assert_eq!(hook.suspend_count(), 1);
    assert_eq!(hook.restore_count(), 1);
    assert_eq!(result.takes.len(), 2);
    assert!(result.recorded_loopback.is_some());
    let first = &result.takes[0];
    assert!(
        (first.direct_delay_samples - 480.0).abs() < 8.0,
        "delay {}",
        first.direct_delay_samples
    );
    assert!(
        first.analysis.peak_amplitude > 0.01,
        "peak {} db {} delay {}",
        first.analysis.peak_amplitude,
        first.analysis.peak_db,
        first.direct_delay_samples
    );
    assert!(!first.analysis.magnitude.is_empty());
    let drift = result.drift.expect("loopback drift estimate");
    assert!(drift.ppm.abs() < 1.0, "{drift:?}");
    assert!(result.recorded_input.len() == 31_200);
}

#[test]
fn a_flat_system_measures_flat_in_the_bass() {
    let config = MeasureConfig {
        output_uid: "output-uid".to_string(),
        input_uid: "input-uid".to_string(),
        ..MeasureConfig::default()
    };
    let sample_rate = config.sample_rate;
    let backend = FakeBackend::new(FakeBehavior::Success {
        delay: 700,
        gain: 0.5,
    });
    let session =
        MeasurementSession::start_with(config, options(backend, Arc::new(FakeHook::new())))
            .unwrap();
    let result = session.wait().unwrap();
    let ir: Vec<f64> = result.takes[0].ir.iter().map(|s| f64::from(*s)).collect();
    let curve = nf_room::magnitude_spectrum(&ir, sample_rate)
        .unwrap()
        .smoothed_log_curve(20.0, 20_000.0, 192, 6.0)
        .unwrap();
    for (hz, db) in curve {
        assert!(db.abs() < 0.5, "{hz:.1} Hz reads {db:.2} dB");
    }
}

#[test]
fn noise_on_a_loopback_input_is_not_a_time_reference() {
    let mut backend = FakeBackend::new(FakeBehavior::Success {
        delay: 480,
        gain: 1.0,
    });
    backend.loopback_noise = Some(3.0e-5);
    let options = options(backend, Arc::new(FakeHook::new()));
    let session = MeasurementSession::start_with(test_config(), options).unwrap();
    let result = session.wait().unwrap();
    for take in &result.takes {
        assert_eq!(take.loopback_delay_samples, None);
    }
    assert!(result.warnings.contains(&MeasureWarning::ReferenceMissing));
}

#[test]
fn an_input_the_system_processes_is_a_warning() {
    for processed_input in [false, true] {
        let mut backend = FakeBackend::new(FakeBehavior::Success {
            delay: 480,
            gain: 1.0,
        });
        backend.processed_input = processed_input;
        let options = options(backend, Arc::new(FakeHook::new()));
        let session = MeasurementSession::start_with(test_config(), options).unwrap();
        let warnings = session.wait().unwrap().warnings;
        assert_eq!(
            warnings.contains(&MeasureWarning::ProcessedInput),
            processed_input,
            "{warnings:?}"
        );
    }
}

#[test]
fn cancellation_restores_the_hook() {
    let hook = Arc::new(FakeHook::new());
    let session = MeasurementSession::start_with(
        test_config(),
        options(
            FakeBackend::new(FakeBehavior::CancelForever),
            Arc::clone(&hook),
        ),
    )
    .unwrap();
    std::thread::sleep(Duration::from_millis(40));
    session.cancel();
    let error = session.wait().unwrap_err();
    assert!(matches!(error, MeasureError::Cancelled));
    assert_eq!(hook.suspend_count(), 1);
    assert_eq!(hook.restore_count(), 1);
}

#[test]
fn backend_error_restores_the_hook() {
    let hook = Arc::new(FakeHook::new());
    let session = MeasurementSession::start_with(
        test_config(),
        options(FakeBackend::new(FakeBehavior::FailStart), Arc::clone(&hook)),
    )
    .unwrap();
    let error = session.wait().unwrap_err();
    assert!(matches!(error, MeasureError::Backend(_)));
    assert_eq!(hook.suspend_count(), 1);
    assert_eq!(hook.restore_count(), 1);
}

#[test]
fn capture_error_restores_the_hook() {
    let hook = Arc::new(FakeHook::new());
    let session = MeasurementSession::start_with(
        test_config(),
        options(
            FakeBackend::new(FakeBehavior::FailAfter { frames: 1_000 }),
            Arc::clone(&hook),
        ),
    )
    .unwrap();
    let error = session.wait().unwrap_err();
    assert!(matches!(error, MeasureError::Backend(_)));
    assert_eq!(hook.restore_count(), 1);
}

#[test]
fn suspended_live_tap_is_not_restored_when_suspend_fails() {
    let hook = Arc::new(FakeHook::new());
    hook.fail_suspend.store(true, Ordering::SeqCst);
    let Err(error) = MeasurementSession::start_with(
        test_config(),
        options(FakeBackend::new(FakeBehavior::FailStart), Arc::clone(&hook)),
    ) else {
        panic!("start should have failed");
    };
    assert!(matches!(error, MeasureError::Backend(_)));
    assert_eq!(hook.suspend_count(), 1);
    assert_eq!(hook.restore_count(), 0);
}

fn level_config() -> LevelCheckConfig {
    LevelCheckConfig {
        output_uid: "output-uid".to_string(),
        output_channel: 0,
        input_uid: "input-uid".to_string(),
        input_channel: 0,
        sample_rate: 48_000,
        level_dbfs: -20.0,
        burst_s: 0.5,
    }
}

#[test]
fn silence_before_the_input_delivers_does_not_lower_the_noise_floor() {
    // The room is at -40 dBFS, and the input starts after 90 % of the pre-roll.
    let late_input = |pre_roll: usize| {
        let mut backend = FakeBackend::new(FakeBehavior::Success {
            delay: 480,
            gain: 1.0,
        });
        backend.silent_frames = pre_roll * 9 / 10;
        backend.room_noise = 0.01;
        backend
    };
    let check = SessionOptions::new().with_backend(Box::new(late_input(24_000)));
    let level = level_check(&level_config(), check).unwrap();
    let floor = level.noise_floor_dbfs.unwrap();
    assert!((floor + 40.0).abs() < 0.1, "level check: {floor}");
    assert!((level.snr_db.unwrap() - 20.0).abs() < 1.5, "{level:?}");
    assert_eq!(level.bands.full.noise_floor_dbfs, Some(floor));

    let options = options(late_input(4_800), Arc::new(FakeHook::new()));
    let session = MeasurementSession::start_with(test_config(), options).unwrap();
    let result = session.wait().unwrap();
    let floor = result.diagnostics.noise_floor_dbfs.unwrap();
    assert!((floor + 40.0).abs() < 0.1, "measurement: {floor}");
    assert!(result.warnings.contains(&MeasureWarning::NoisyRoom));
}

#[test]
fn level_check_reports_level_and_noise_floor() {
    let config = level_config();
    let hook = Arc::new(FakeHook::new());
    let result = level_check(
        &config,
        SessionOptions::new()
            .with_backend(Box::new(FakeBackend::new(FakeBehavior::Success {
                delay: 32,
                gain: 1.0,
            })))
            .with_hook(hook.clone()),
    )
    .unwrap();
    assert!((result.rms_dbfs + 20.0).abs() < 1.5, "{result:?}");
    assert!(!result.clipped);
    assert_eq!(result.noise_floor_dbfs, Some(-120.0));
    assert!((result.bands.full.rms_dbfs - result.rms_dbfs).abs() < 1e-4);
    assert!(result.bands.mid.rms_dbfs > -40.0, "{:?}", result.bands);
    assert_eq!(hook.suspend_count(), 1);
    assert_eq!(hook.restore_count(), 1);
}

#[test]
fn a_cancelled_level_check_stops_and_gives_live_audio_back() {
    let hook = Arc::new(FakeHook::new());
    let options = SessionOptions::new()
        .with_backend(Box::new(FakeBackend::new(FakeBehavior::CancelForever)))
        .with_hook(hook.clone());
    let cancel = CancelToken::new();
    let result = level_check_with(&level_config(), options, &cancel, &mut |_| cancel.cancel());
    assert!(matches!(result, Err(MeasureError::Cancelled)), "{result:?}");
    assert_eq!(hook.restore_count(), 1);
}

#[test]
fn pink_noise_is_deterministic_finite_and_normalised() {
    let first = pink_noise(4_800, 48_000, 7);
    let second = pink_noise(4_800, 48_000, 7);
    assert_eq!(first, second);
    assert_eq!(first.len(), 4_800);
    assert!(first.iter().all(|sample| sample.is_finite()));
    let peak = first
        .iter()
        .fold(0.0_f32, |acc, sample| acc.max(sample.abs()));
    assert!((peak - 1.0).abs() < 1e-4, "{peak}");
    assert_ne!(first, pink_noise(4_800, 48_000, 8));
}
