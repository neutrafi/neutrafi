//! Platform hooks: until a backend is installed every platform query gives the
//! Unsupported answer; afterwards the installed backend answers, and a second
//! install is ignored. This is its own test binary because the installed
//! platform is process-wide, so it must not share a process with other tests.

use nf_measure::{
    default_output_uid, install_platform, list_input_devices, output_channel_count,
    permission_status, play_noise_burst, request_permission, CancelToken, CapturePlan, CaptureSink,
    InputDevice, MeasureError, MeasurementBackend, NoiseBurstConfig, PermissionStatus, Platform,
    PlaybackBackend, PlaybackOptions, PlaybackPlan,
};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::Duration;

static PLAYS: AtomicUsize = AtomicUsize::new(0);

struct NoCapture;

impl MeasurementBackend for NoCapture {
    fn start(&mut self, _: &CapturePlan, _: Arc<CaptureSink>) -> Result<(), MeasureError> {
        Err(MeasureError::Backend(
            "test backend does not capture".to_string(),
        ))
    }

    fn wait(
        &mut self,
        _: &CancelToken,
        _: &mut dyn FnMut(&CaptureSink),
    ) -> Result<(), MeasureError> {
        Err(MeasureError::Backend(
            "test backend does not capture".to_string(),
        ))
    }

    fn stop(&mut self) {}
}

struct CountingPlayback;

impl PlaybackBackend for CountingPlayback {
    fn play(&mut self, _: &PlaybackPlan, _: &CancelToken) -> Result<Option<u64>, MeasureError> {
        PLAYS.fetch_add(1, Ordering::SeqCst);
        Ok(None)
    }

    fn stop(&mut self) {}
}

fn measurement_backend() -> Box<dyn MeasurementBackend> {
    Box::new(NoCapture)
}

fn playback_backend() -> Box<dyn PlaybackBackend> {
    Box::new(CountingPlayback)
}

fn no_devices() -> Result<Vec<InputDevice>, MeasureError> {
    Ok(Vec::new())
}

fn refused_devices() -> Result<Vec<InputDevice>, MeasureError> {
    Err(MeasureError::Backend("second platform".to_string()))
}

fn output_uid() -> Result<String, MeasureError> {
    Ok("fake-output".to_string())
}

fn two_channels(_uid: &str) -> Result<u32, MeasureError> {
    Ok(2)
}

fn authorized() -> PermissionStatus {
    PermissionStatus::Authorized
}

fn denied(_timeout: Duration) -> PermissionStatus {
    PermissionStatus::Denied
}

static FIRST: Platform = Platform {
    measurement_backend,
    playback_backend,
    list_input_devices: no_devices,
    default_output_uid: output_uid,
    output_channel_count: two_channels,
    permission_status: authorized,
    request_permission: denied,
};

static SECOND: Platform = Platform {
    measurement_backend,
    playback_backend,
    list_input_devices: refused_devices,
    default_output_uid: output_uid,
    output_channel_count: two_channels,
    permission_status: authorized,
    request_permission: denied,
};

fn burst() -> NoiseBurstConfig {
    NoiseBurstConfig {
        output_uid: "fake-output".to_string(),
        sample_rate: 48_000,
        level_dbfs: -20.0,
        burst_s: 0.25,
        pad_s: 0.0,
    }
}

#[test]
fn platform_hooks_answer_unsupported_until_one_is_installed() {
    assert!(matches!(
        list_input_devices(),
        Err(MeasureError::Unsupported(_))
    ));
    assert!(matches!(
        default_output_uid(),
        Err(MeasureError::Unsupported(_))
    ));
    assert!(matches!(
        output_channel_count("fake-output"),
        Err(MeasureError::Unsupported(_))
    ));
    assert!(matches!(permission_status(), PermissionStatus::Unknown));
    assert!(matches!(
        request_permission(Duration::ZERO),
        PermissionStatus::Unknown
    ));
    assert!(matches!(
        play_noise_burst(&burst(), PlaybackOptions::new()),
        Err(MeasureError::Unsupported(_))
    ));
    assert_eq!(PLAYS.load(Ordering::SeqCst), 0);

    install_platform(&FIRST);
    install_platform(&SECOND);

    assert!(list_input_devices().expect("installed").is_empty());
    assert_eq!(default_output_uid().expect("installed"), "fake-output");
    assert_eq!(output_channel_count("fake-output").expect("installed"), 2);
    assert!(matches!(permission_status(), PermissionStatus::Authorized));
    assert!(matches!(
        request_permission(Duration::ZERO),
        PermissionStatus::Denied
    ));
    play_noise_burst(&burst(), PlaybackOptions::new()).expect("playback through the platform");
    assert_eq!(PLAYS.load(Ordering::SeqCst), 1);
}
