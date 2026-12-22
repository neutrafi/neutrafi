use super::*;
use nf_devices::{
    AudioDevice, AudioProcess, DeviceBackend, DeviceError, DeviceMonitor, DeviceMute, DeviceVolume,
    Platform, ProcessAudioCapability,
};
use std::sync::atomic::{AtomicBool, Ordering};

/// A fake output whose hardware refuses the first volume write, or rounds each
/// one to `1 / steps`. Every other call goes to the fake.
struct AwkwardVolume {
    inner: FakeBackend,
    refused: AtomicBool,
    steps: Option<f32>,
}

impl DeviceBackend for AwkwardVolume {
    fn platform(&self) -> Platform {
        self.inner.platform()
    }
    fn list_devices(&self) -> Result<Vec<AudioDevice>, DeviceError> {
        self.inner.list_devices()
    }
    fn default_output_uid(&self) -> Result<Option<String>, DeviceError> {
        self.inner.default_output_uid()
    }
    fn set_default_output(&self, uid: &str) -> Result<(), DeviceError> {
        self.inner.set_default_output(uid)
    }
    fn get_volume(&self, uid: &str) -> Result<Option<DeviceVolume>, DeviceError> {
        self.inner.get_volume(uid)
    }
    fn set_volume(&self, uid: &str, level: f32) -> Result<DeviceVolume, DeviceError> {
        if !self.refused.swap(true, Ordering::SeqCst) {
            return Err(DeviceError::Unsupported("refused the step".to_string()));
        }
        let level = self
            .steps
            .map_or(level, |steps| (level * steps).round() / steps);
        self.inner.set_volume(uid, level)
    }
    fn get_mute(&self, uid: &str) -> Result<Option<DeviceMute>, DeviceError> {
        self.inner.get_mute(uid)
    }
    fn set_mute(&self, uid: &str, muted: bool) -> Result<DeviceMute, DeviceError> {
        self.inner.set_mute(uid, muted)
    }
    fn set_sample_rate(&self, uid: &str, rate: f64) -> Result<AudioDevice, DeviceError> {
        self.inner.set_sample_rate(uid, rate)
    }
    fn list_audio_processes(&self) -> Result<Vec<AudioProcess>, DeviceError> {
        self.inner.list_audio_processes()
    }
    fn process_capability(&self) -> ProcessAudioCapability {
        self.inner.process_capability()
    }
    fn monitor(&self) -> Result<DeviceMonitor, DeviceError> {
        self.inner.monitor()
    }
}

fn writable_output(uid: &str, level: f32) -> AudioDevice {
    let mut device = sample_output(uid, "Desk speakers");
    device.volume = Some(DeviceVolume {
        level,
        writable: true,
        path: "hardware".to_string(),
    });
    device
}

#[test]
fn a_volume_that_cannot_be_read_is_skipped_with_the_reason() {
    let backend = FakeBackend::with_devices(vec![writable_output("out-1", 0.3)]);
    let probe = volume_round_trip(&backend, "no-such-output");
    assert_eq!(probe.status, "skipped");
    assert!(
        probe.detail.starts_with("Volume could not be read:"),
        "{}",
        probe.detail
    );
    assert_eq!(probe.original_percent, None);
    assert_eq!(probe.probe_percent, None);
}

#[test]
fn a_refused_step_fails_the_probe_but_the_volume_is_still_restored() {
    let backend = AwkwardVolume {
        inner: FakeBackend::with_devices(vec![writable_output("out-1", 0.40)]),
        refused: AtomicBool::new(false),
        steps: None,
    };
    let probe = volume_round_trip(&backend, "out-1");
    assert_eq!(probe.status, "fail");
    assert_eq!(
        probe.detail,
        "The output did not follow a small volume change. Volume was restored."
    );
    assert_eq!(probe.original_percent, Some(40.0));
    assert_eq!(probe.probe_percent, Some(40.0));
    assert_eq!(probe.restored_percent, Some(40.0));
}

#[test]
fn an_output_with_coarse_steps_passes_the_probe() {
    // 16 steps, as many USB DACs and televisions have: one point rounds back.
    for (level, points) in [(0.375, 6.0), (0.75, 6.0), (0.0, 6.0)] {
        let backend = AwkwardVolume {
            inner: FakeBackend::with_devices(vec![writable_output("out-1", level)]),
            refused: AtomicBool::new(true),
            steps: Some(16.0),
        };
        let probe = volume_round_trip(&backend, "out-1");
        assert_eq!(probe.status, "pass", "{}", probe.detail);
        assert_eq!(
            probe.detail,
            format!("Stepped the volume by {points} points and restored it.")
        );
        let restored = backend.get_volume("out-1").unwrap().unwrap().level;
        assert_eq!(restored, level);
    }
}

#[test]
fn an_output_that_ignores_every_volume_write_fails_the_probe() {
    let backend = AwkwardVolume {
        inner: FakeBackend::with_devices(vec![writable_output("out-1", 1.0)]),
        refused: AtomicBool::new(true),
        steps: Some(1.0),
    };
    assert_eq!(volume_round_trip(&backend, "out-1").status, "fail");
}

#[test]
fn a_failed_volume_probe_turns_the_devices_check_into_a_fail() {
    let outputs = device_rows(&[sample_output("out", "Speakers")]);
    let probe = VolumeProbe {
        status: "fail".to_string(),
        detail: "Volume could not be restored automatically.".to_string(),
        original_percent: Some(30.0),
        probe_percent: Some(31.0),
        restored_percent: Some(31.0),
    };
    let verdict = devices_verdict(outputs, Some(probe));
    assert_eq!(verdict.status, "fail");
    assert_eq!(
        verdict.summary,
        "1 output and 0 input devices. Volume could not be restored automatically."
    );
}

#[test]
fn diagnostics_correction_command_passes_on_a_private_stage() {
    let check = diagnostics_correction().expect("correction check");
    assert_eq!(check.status, "pass");
    assert!(check.enabled);
    assert_eq!(check.stage_count, 1);
    assert!(check.bypass_engaged && check.bypass_released);
    assert_eq!(check.channel_delay_ms, [0.0, 1.0]);
    assert!(check.crossfade_completed);
    assert!(check
        .summary
        .starts_with("Correction enabled with 1 stage."));
}

#[test]
fn survey_check_fails_when_another_recording_in_the_folder_is_damaged() {
    let root = std::env::temp_dir().join(format!(
        "nf-survey-check-damaged-{}-{}",
        std::process::id(),
        unix_millis()
    ));
    let captures = root.join("surveys/damaged-survey/captures");
    fs::create_dir_all(&captures).expect("captures folder");
    fs::write(captures.join("old-left.wav"), b"not audio").expect("wav");
    fs::write(captures.join("old-left.json"), b"{}").expect("sidecar");

    let check = survey_roundtrip(&root, "damaged-survey").expect("roundtrip ran");
    assert_eq!(check.status, "fail");
    assert_eq!(check.restored, 1);
    assert_eq!(check.restore_failures, 1);
    assert!(check.sha256_matches);
    assert!(check.deleted);
    assert!(check.summary.starts_with("The recording did not survive"));
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn loopback_request_needs_both_device_ids() {
    let request = LoopbackRequest {
        input_uid: "  ".to_string(),
        input_channel: 0,
        output_uid: "out".to_string(),
        left_channel: 0,
        right_channel: 1,
        loopback_channel: None,
        level_dbfs: -20.0,
    };
    let error = validate_loopback_request(&request).unwrap_err();
    assert_eq!(error.code, "diagnostics.invalid");
    assert_eq!(error.message, "Choose an input and an output device first.");
}

#[test]
fn a_loopback_channel_without_an_snr_is_a_failed_check() {
    let mut left = arrival(1.0, None);
    left.snr_db = None;
    let right = arrival(1.0, Some(40.0));
    let verdict = summarize_loopback(&left, &right);
    assert_eq!(verdict.status, "fail");
    assert_eq!(
        verdict.warnings,
        vec!["Left SNR could not be estimated.".to_string()]
    );
}
