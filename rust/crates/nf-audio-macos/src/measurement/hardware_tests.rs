//! Core Audio hardware checks. They need a microphone or a BlackHole loopback,
//! TCC permission and `NF_HW_TEST=1`, so they are ignored by default.

use super::*;
use nf_room::sweep::SweepSpec;
use std::sync::mpsc::RecvTimeoutError;
use std::time::Duration;

/// Hand the Core Audio backend to nf-measure. Repeat calls are ignored.
fn install() {
    nf_measure::install_platform(&super::PLATFORM);
}

#[test]
#[ignore = "requires NF_HW_TEST=1, a microphone and TCC permission"]
fn hardware_default_devices_capture_an_ir_peak() {
    install();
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
    install();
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
    install();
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
    install();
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
