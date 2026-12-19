use super::fake::{FakeBackend, FakeBehavior, FakeHook};
use super::*;
use nf_room::sweep::SweepSpec;
use std::sync::atomic::Ordering;
use std::sync::mpsc::RecvTimeoutError;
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
        (first.direct_delay_samples - 5_280.0).abs() < 8.0,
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

#[test]
fn level_check_reports_level_and_noise_floor() {
    let config = LevelCheckConfig {
        output_uid: "output-uid".to_string(),
        output_channel: 0,
        input_uid: "input-uid".to_string(),
        input_channel: 0,
        sample_rate: 48_000,
        level_dbfs: -20.0,
        burst_s: 0.5,
    };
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
#[ignore = "requires NF_HW_TEST=1, a microphone and TCC permission"]
fn hardware_default_devices_capture_an_ir_peak() {
    if std::env::var("NF_HW_TEST").ok().as_deref() != Some("1") {
        eprintln!("skipping hardware test: set NF_HW_TEST=1 to run it");
        return;
    }
    let status = permission_status();
    let status = if status.is_authorized() {
        status
    } else {
        request_permission(Duration::from_secs(15))
    };
    if !status.is_authorized() {
        eprintln!("skipping hardware test: microphone permission is {status:?}");
        return;
    }
    let output_uid = default_output_uid().expect("default output");
    let devices = list_input_devices().expect("input devices");
    eprintln!("default output: {output_uid}");
    for device in &devices {
        eprintln!("input: {device:?}");
    }
    let Some(input) = devices
        .iter()
        .find(|device| device.is_default)
        .or_else(|| devices.first())
    else {
        eprintln!("skipping hardware test: no input device");
        return;
    };
    let config = MeasureConfig {
        output_uid,
        output_channel: 0,
        input_uid: input.uid.clone(),
        input_channel: 0,
        loopback_channel: None,
        sample_rate: 48_000,
        sweep_spec: SweepSpec {
            duration_s: 1.0,
            fade_s: 0.01,
            ..SweepSpec::default()
        },
        level_dbfs: -20.0,
        repeats: 1,
        pre_roll_s: 0.3,
        tail_s: 0.5,
        gap_s: 0.2,
    };
    let session = MeasurementSession::start_with(config, SessionOptions::new()).expect("start");
    let deadline = std::time::Instant::now() + Duration::from_secs(30);
    loop {
        match session.recv_timeout(Duration::from_millis(250)) {
            Ok(SessionEvent::Done(result)) => {
                let take = result.takes.first().expect("one take");
                assert!(take.ir.len() > 1_000);
                assert!(take.analysis.peak_amplitude > 1.0e-6, "{:?}", take.analysis);
                eprintln!(
                    "hardware measurement: input={} peak_db={:.1} delay={:.1} warnings={:?}",
                    input.uid, take.analysis.peak_db, take.direct_delay_samples, result.warnings
                );
                break;
            }
            Ok(SessionEvent::Error(error)) => panic!("hardware measurement failed: {error}"),
            Ok(_) => {}
            Err(RecvTimeoutError::Timeout) => {
                if std::time::Instant::now() > deadline {
                    session.cancel();
                    panic!("hardware measurement timed out");
                }
            }
            Err(RecvTimeoutError::Disconnected) => panic!("measurement worker disappeared"),
        }
    }
    session.join().expect("join");
}

#[test]
#[ignore = "requires NF_HW_TEST=1 and a BlackHole device with at least two output channels"]
fn hardware_playback_routes_to_two_channels() {
    if std::env::var("NF_HW_TEST").ok().as_deref() != Some("1") {
        eprintln!("skipping hardware test: set NF_HW_TEST=1 to run it");
        return;
    }
    let output = list_input_devices()
        .unwrap()
        .into_iter()
        .find(|device| device.uid.contains("BlackHole") && device.output_channels >= 2)
        .expect("BlackHole output with two channels");
    let config = SweepPlaybackConfig {
        output_uid: output.uid,
        sweep_spec: SweepSpec {
            duration_s: 1.0,
            ..SweepSpec::default()
        },
        ..SweepPlaybackConfig::default()
    };
    play_sweep(
        &config,
        PlaybackOptions::new().with_output_route(OutputRoute::Channels(vec![0, 1])),
    )
    .unwrap();
}

#[test]
#[ignore = "requires NF_HW_TEST=1 and a BlackHole 2ch virtual loopback device"]
fn hardware_virtual_loopback_captures_a_loud_ir() {
    if std::env::var("NF_HW_TEST").ok().as_deref() != Some("1") {
        eprintln!("skipping hardware test: set NF_HW_TEST=1 to run it");
        return;
    }
    let devices = list_input_devices().expect("input devices");
    let Some(loopback) = devices
        .iter()
        .find(|device| device.uid.contains("BlackHole") && device.output_channels > 0)
    else {
        eprintln!("skipping hardware loopback test: no BlackHole device");
        return;
    };
    let config = MeasureConfig {
        output_uid: loopback.uid.clone(),
        output_channel: 0,
        input_uid: loopback.uid.clone(),
        input_channel: 0,
        loopback_channel: None,
        sample_rate: 48_000,
        sweep_spec: SweepSpec {
            duration_s: 1.0,
            fade_s: 0.01,
            ..SweepSpec::default()
        },
        level_dbfs: -20.0,
        repeats: 1,
        pre_roll_s: 0.3,
        tail_s: 0.5,
        gap_s: 0.2,
    };
    let session = MeasurementSession::start_with(config, SessionOptions::new()).expect("start");
    let result = session.wait().expect("loopback measurement");
    let take = result.takes.first().expect("one take");
    eprintln!(
        "virtual loopback: peak_db={:.1} delay={:.1} ir={} warnings={:?}",
        take.analysis.peak_db,
        take.direct_delay_samples,
        take.ir.len(),
        result.warnings
    );
    assert!(
        take.analysis.peak_db > -40.0,
        "virtual loopback should capture the sweep, got {} dB",
        take.analysis.peak_db
    );
}

#[test]
#[ignore = "requires NF_HW_TEST=1 and two different input/output devices"]
fn hardware_mixed_devices_build_a_compensated_aggregate() {
    if std::env::var("NF_HW_TEST").ok().as_deref() != Some("1") {
        eprintln!("skipping hardware test: set NF_HW_TEST=1 to run it");
        return;
    }
    let output_uid = default_output_uid().expect("default output");
    let devices = list_input_devices().expect("input devices");
    let Some(input) = devices
        .iter()
        .find(|device| device.transport == TransportType::BuiltIn)
    else {
        eprintln!("skipping mixed-device test: no built-in input");
        return;
    };
    if input.uid == output_uid {
        eprintln!("skipping mixed-device test: default input and output are the same device");
        return;
    }
    let config = MeasureConfig {
        output_uid,
        output_channel: 0,
        input_uid: input.uid.clone(),
        input_channel: 0,
        loopback_channel: None,
        sample_rate: 48_000,
        sweep_spec: SweepSpec {
            duration_s: 0.5,
            fade_s: 0.005,
            ..SweepSpec::default()
        },
        level_dbfs: -20.0,
        repeats: 1,
        pre_roll_s: 0.3,
        tail_s: 0.5,
        gap_s: 0.2,
    };
    let session = MeasurementSession::start(config).expect("start");
    match session.wait() {
        Ok(result) => {
            assert!(!result.recorded_input.is_empty());
            assert!(result
                .warnings
                .contains(&MeasureWarning::DriftWithoutReference));
            eprintln!(
                "mixed-device aggregate captured {} frames, warnings={:?}",
                result.recorded_input.len(),
                result.warnings
            );
        }
        Err(MeasureError::NoSignal) => {
            eprintln!("mixed-device aggregate captured but found no acoustic direct sound");
        }
        Err(error) => panic!("mixed-device measurement failed: {error}"),
    }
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
