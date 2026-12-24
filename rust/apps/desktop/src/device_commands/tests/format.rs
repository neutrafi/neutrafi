//! Output format commands on the fake backend: the range and depth checks,
//! the connected-output rule, and how backend refusals reach the UI codes.

use super::*;
use crate::device_commands::format_commands::{
    check_bit_depth, check_buffer_frames, read_format, set_bit_depth, set_buffer_frames,
};
use crate::device_commands::output_commands::change_sample_rate;
use nf_devices::{FrameRange, OutputFormat};

fn fake_service(device: AudioDevice) -> (FakeBackend, DeviceService) {
    let backend = FakeBackend::with_devices(vec![device]);
    let service = DeviceService::new(Box::new(backend.clone()));
    (backend, service)
}

fn format_with_range() -> OutputFormat {
    OutputFormat {
        channels: 2,
        buffer_frames: Some(256),
        buffer_frames_range: Some(FrameRange { min: 64, max: 1024 }),
        buffer_writable: true,
        bit_depth: Some(24),
        available_bit_depths: vec![16, 24],
        bit_depth_writable: true,
        read_only_reason: None,
    }
}

#[test]
fn buffer_checks_use_the_reported_range_only_when_there_is_one() {
    let format = format_with_range();
    assert!(check_buffer_frames(&format, 64).is_ok());
    assert!(check_buffer_frames(&format, 1024).is_ok());
    let error = check_buffer_frames(&format, 32).unwrap_err();
    assert_eq!(error.code, "outputs.buffer_invalid");
    assert!(error.message.contains("64 to 1024"));
    let unranged = OutputFormat {
        buffer_frames_range: None,
        ..format
    };
    assert!(check_buffer_frames(&unranged, 3).is_ok());
}

#[test]
fn bit_depth_checks_refuse_only_depths_the_device_lacks() {
    let format = format_with_range();
    assert!(check_bit_depth(&format, 16).is_ok());
    assert_eq!(
        check_bit_depth(&format, 32).unwrap_err().code,
        "outputs.bit_depth_invalid"
    );
    let unknown = OutputFormat {
        available_bit_depths: Vec::new(),
        ..format
    };
    assert!(check_bit_depth(&unknown, 32).is_ok());
}

#[test]
fn reads_and_sets_go_through_the_backend_and_come_back_updated() {
    let (_backend, service) = fake_service(sample_output("out", "Out"));
    let before = read_format(&service, "out").expect("read");
    assert_eq!(before.buffer_frames, Some(256));
    assert_eq!(before.channels, 2);

    let after = set_buffer_frames(&service, "out", 512, false).expect("buffer");
    assert_eq!(after.buffer_frames, Some(512));
    let after = set_bit_depth(&service, "out", 32, false).expect("depth");
    assert_eq!(after.bit_depth, Some(32));
    assert_eq!(
        read_format(&service, "out").unwrap().buffer_frames,
        Some(512)
    );
}

#[test]
fn a_format_does_not_change_during_a_measurement() {
    let (_backend, service) = fake_service(sample_output("out", "Out"));
    let before = read_format(&service, "out").expect("read");
    let refused = [
        set_buffer_frames(&service, "out", 512, true).map(|_| ()),
        set_bit_depth(&service, "out", 32, true).map(|_| ()),
    ];
    for error in refused {
        assert_eq!(error.unwrap_err().code, "outputs.survey_active");
    }
    assert_eq!(read_format(&service, "out").expect("read"), before);

    let rate = change_sample_rate(&service, "out", 44_100.0, true).unwrap_err();
    let expected = if cfg!(target_os = "windows") {
        "outputs.sample_rate_unsupported"
    } else {
        "outputs.survey_active"
    };
    assert_eq!(rate.code, expected);
}

#[test]
fn format_commands_refuse_missing_and_disconnected_outputs() {
    let (_backend, service) = fake_service(sample_output("out", "Out"));
    assert_eq!(
        read_format(&service, "gone").unwrap_err().code,
        "outputs.device_not_found"
    );
    let (_backend, service) = fake_service(AudioDevice {
        alive: false,
        ..sample_output("out", "Out")
    });
    assert_eq!(
        set_bit_depth(&service, "out", 24, false).unwrap_err().code,
        "outputs.device_missing"
    );
}

#[test]
fn out_of_range_writes_never_reach_the_backend() {
    let (backend, service) = fake_service(sample_output("out", "Out"));
    backend.set_format("out", format_with_range());
    let error = set_buffer_frames(&service, "out", 8, false).unwrap_err();
    assert_eq!(error.code, "outputs.buffer_invalid");
    let error = set_bit_depth(&service, "out", 32, false).unwrap_err();
    assert_eq!(error.code, "outputs.bit_depth_invalid");
    assert_eq!(
        read_format(&service, "out").unwrap().buffer_frames,
        Some(256)
    );
}

#[test]
fn backend_refusals_keep_their_unsupported_code_and_reason() {
    let (backend, service) = fake_service(sample_output("out", "Out"));
    let read_only = OutputFormat {
        buffer_writable: false,
        ..format_with_range()
    };
    backend.set_format("out", read_only);
    let error = set_buffer_frames(&service, "out", 128, false).unwrap_err();
    assert_eq!(error.code, "devices.unsupported");
    assert!(error.message.contains("read-only"));
}
