//! Fake backend output format: the default format, buffer and bit-depth
//! writes, and the refusals a read-only or out-of-range request gets.

use super::*;
use crate::types::FrameRange;

#[test]
fn default_format_reports_buffer_range_depths_and_channels() {
    let backend = FakeBackend::with_devices(vec![sample_output("out", "Out")]);
    let format = backend.output_format("out").unwrap();
    assert_eq!(format.channels, 2);
    assert_eq!(format.buffer_frames, Some(256));
    assert_eq!(
        format.buffer_frames_range,
        Some(FrameRange { min: 16, max: 4096 })
    );
    assert_eq!(format.bit_depth, Some(24));
    assert_eq!(format.available_bit_depths, vec![16, 24, 32]);
    assert!(format.buffer_writable && format.bit_depth_writable);
}

#[test]
fn buffer_and_bit_depth_writes_are_kept_and_returned() {
    let backend = FakeBackend::with_devices(vec![sample_output("out", "Out")]);
    let format = backend.set_buffer_frames("out", 512).unwrap();
    assert_eq!(format.buffer_frames, Some(512));
    let format = backend.set_bit_depth("out", 32).unwrap();
    assert_eq!(format.bit_depth, Some(32));
    let again = backend.output_format("out").unwrap();
    assert_eq!(again.buffer_frames, Some(512));
    assert_eq!(again.bit_depth, Some(32));
}

#[test]
fn bad_format_writes_fail_with_the_matching_code() {
    let backend = FakeBackend::with_devices(vec![sample_output("out", "Out")]);
    let table = [
        (backend.set_buffer_frames("out", 8), "devices.invalid"),
        (backend.set_buffer_frames("out", 8192), "devices.invalid"),
        (backend.set_bit_depth("out", 20), "devices.unsupported"),
        (
            backend.set_buffer_frames("missing", 256),
            "devices.not_found",
        ),
        (backend.set_bit_depth("missing", 24), "devices.not_found"),
    ];
    for (result, code) in table {
        assert_eq!(result.expect_err("write must fail").code(), code);
    }
    assert_eq!(
        backend.output_format("out").unwrap().buffer_frames,
        Some(256)
    );
}

#[test]
fn read_only_formats_refuse_writes_with_a_reason() {
    let backend = FakeBackend::with_devices(vec![sample_output("out", "Out")]);
    let read_only = OutputFormat {
        buffer_writable: false,
        bit_depth_writable: false,
        ..backend.output_format("out").unwrap()
    };
    backend.set_format("out", read_only);
    let buffer = backend.set_buffer_frames("out", 128).unwrap_err();
    let depth = backend.set_bit_depth("out", 16).unwrap_err();
    assert!(buffer.is_unsupported() && depth.is_unsupported());
    assert!(buffer.to_string().contains("read-only"));
}

#[test]
fn a_format_without_a_buffer_range_accepts_any_frame_count() {
    let backend = FakeBackend::with_devices(vec![sample_output("out", "Out")]);
    let unranged = OutputFormat {
        buffer_frames_range: None,
        ..backend.output_format("out").unwrap()
    };
    backend.set_format("out", unranged);
    assert_eq!(
        backend.set_buffer_frames("out", 3).unwrap().buffer_frames,
        Some(3)
    );
}
