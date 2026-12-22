//! Hardware-free checks of the Windows measurement helpers. They run on every
//! platform: endpoint and transport mapping, microphone privacy values, channel
//! routing, the stream error mapping and the run deadlines.

use nf_audio_windows::measurement::devices::{
    input_device, transport_from_enumerator, CaptureEndpoint,
};
use nf_audio_windows::measurement::errors::{
    stream_error, AUDCLNT_E_DEVICE_INVALIDATED, AUDCLNT_E_SERVICE_NOT_RUNNING, E_ACCESSDENIED,
};
use nf_audio_windows::measurement::privacy::permission_from_switches;
use nf_audio_windows::measurement::route::{
    default_channel_mask, input_selection, output_mask, run_deadline, select_frames,
};
use nf_measure::{MeasureError, OutputRoute, PermissionStatus, TransportType};
use std::time::Duration;

fn endpoint(enumerator: &str) -> CaptureEndpoint {
    CaptureEndpoint {
        uid: "{0.0.1.00000000}.{abc}".to_string(),
        name: "Microphone (USB Audio)".to_string(),
        channels: 2,
        sample_rate: 48_000,
        enumerator: enumerator.to_string(),
        is_default: true,
    }
}

#[test]
fn enumerator_names_map_to_transports() {
    assert_eq!(transport_from_enumerator("USB"), TransportType::Usb);
    assert_eq!(transport_from_enumerator(" usb\n"), TransportType::Usb);
    assert_eq!(
        transport_from_enumerator("BTHENUM"),
        TransportType::Bluetooth
    );
    assert_eq!(
        transport_from_enumerator("BTHLEDEVICE"),
        TransportType::Bluetooth
    );
    assert_eq!(transport_from_enumerator("HDAUDIO"), TransportType::BuiltIn);
    assert_eq!(
        transport_from_enumerator("INTELAUDIO"),
        TransportType::BuiltIn
    );
    assert_eq!(transport_from_enumerator("ROOT"), TransportType::Unknown);
    assert_eq!(transport_from_enumerator(""), TransportType::Unknown);
}

#[test]
fn capture_endpoint_becomes_an_input_device() {
    let device = input_device(&endpoint("USB"));
    assert_eq!(device.uid, "{0.0.1.00000000}.{abc}");
    assert_eq!(device.name, "Microphone (USB Audio)");
    assert_eq!(device.input_channels, 2);
    assert_eq!(device.output_channels, 0);
    assert_eq!(device.transport, TransportType::Usb);
    assert_eq!(device.nominal_sample_rate, 48_000.0);
    assert_eq!(device.available_sample_rates, vec![48_000.0]);
    assert!(device.is_default);
}

#[test]
fn a_device_without_an_enumerator_is_unknown_transport() {
    let device = input_device(&CaptureEndpoint {
        is_default: false,
        ..endpoint("")
    });
    assert_eq!(device.transport, TransportType::Unknown);
    assert!(!device.is_default);
}

#[test]
fn switch_values_map_to_permission() {
    assert_eq!(
        permission_from_switches(&[None, None, None, None]),
        PermissionStatus::Authorized
    );
    assert_eq!(
        permission_from_switches(&[Some("Allow"), None, Some("Allow"), None]),
        PermissionStatus::Authorized
    );
    assert_eq!(
        permission_from_switches(&[Some("Allow"), None, Some("Deny"), None]),
        PermissionStatus::Denied
    );
    assert_eq!(
        permission_from_switches(&[None, Some("deny"), None, None]),
        PermissionStatus::Denied
    );
    assert_eq!(
        permission_from_switches(&[Some("Deny"), Some("Deny"), Some("Deny"), Some("Deny")]),
        PermissionStatus::Denied
    );
}

#[test]
fn input_selection_puts_the_microphone_first() {
    assert_eq!(input_selection(0, None, 2).unwrap(), vec![0]);
    assert_eq!(input_selection(1, Some(0), 2).unwrap(), vec![1, 0]);
}

#[test]
fn input_selection_rejects_channels_the_device_lacks() {
    assert!(matches!(
        input_selection(2, None, 2),
        Err(MeasureError::InvalidConfig(_))
    ));
    assert!(matches!(
        input_selection(0, Some(2), 2),
        Err(MeasureError::InvalidConfig(_))
    ));
}

#[test]
fn output_mask_marks_each_route_channel() {
    assert_eq!(
        output_mask(&OutputRoute::Channel(1), 4).unwrap(),
        vec![0, 1, 0, 0]
    );
    assert_eq!(
        output_mask(&OutputRoute::Channels(vec![0, 3]), 4).unwrap(),
        vec![1, 0, 0, 1]
    );
    assert!(output_mask(&OutputRoute::Channel(4), 4).is_err());
}

#[test]
fn select_frames_copies_the_chosen_channels_in_order() {
    // Two channels per frame: left and right. Record right, then left.
    let input = [1.0, -1.0, 2.0, -2.0, 3.0, -3.0];
    let mut output = [0.0; 6];
    let frames = select_frames(&input, 2, &[1, 0], &mut output);
    assert_eq!(frames, 3);
    assert_eq!(output, [-1.0, 1.0, -2.0, 2.0, -3.0, 3.0]);
}

#[test]
fn select_frames_stops_at_the_shorter_side() {
    let input = [1.0, 2.0, 3.0, 4.0];
    let mut output = [9.0; 2];
    assert_eq!(select_frames(&input, 1, &[0], &mut output), 2);
    assert_eq!(output, [1.0, 2.0]);

    let mut long = [9.0; 8];
    assert_eq!(select_frames(&input, 1, &[0], &mut long), 4);
    assert_eq!(&long[..4], &[1.0, 2.0, 3.0, 4.0]);
    assert_eq!(&long[4..], &[9.0; 4]);
}

#[test]
fn select_frames_writes_zero_for_a_channel_past_the_frame() {
    let input = [0.5, 0.25];
    let mut output = [9.0; 2];
    assert_eq!(select_frames(&input, 2, &[0, 5], &mut output), 1);
    assert_eq!(output, [0.5, 0.0]);
}

#[test]
fn select_frames_handles_empty_shapes() {
    let mut output = [9.0; 2];
    assert_eq!(select_frames(&[1.0], 0, &[0], &mut output), 0);
    assert_eq!(select_frames(&[1.0], 1, &[], &mut output), 0);
    assert_eq!(output, [9.0; 2]);
}

#[test]
fn default_mask_lists_the_first_speakers() {
    assert_eq!(default_channel_mask(0), 0);
    assert_eq!(default_channel_mask(1), 0x1);
    assert_eq!(default_channel_mask(2), 0x3);
    assert_eq!(default_channel_mask(8), 0xFF);
    assert_eq!(default_channel_mask(32), u32::MAX);
}

#[test]
fn run_deadline_is_the_run_length_plus_slack() {
    assert_eq!(run_deadline(48_000, 48_000), Duration::from_secs(3));
    assert_eq!(run_deadline(0, 48_000), Duration::from_secs(2));
    assert_eq!(run_deadline(24_000, 48_000), Duration::from_millis(2_500));
}

#[test]
fn invalidated_devices_are_a_backend_error() {
    for capture in [true, false] {
        assert!(matches!(
            stream_error(AUDCLNT_E_DEVICE_INVALIDATED, capture),
            MeasureError::Backend(message) if message.contains("removed")
        ));
    }
}

#[test]
fn denied_microphone_is_a_permission_error() {
    assert!(matches!(
        stream_error(E_ACCESSDENIED, true),
        MeasureError::PermissionDenied
    ));
    // The same code on an output stream is a device fault, not the microphone switch.
    assert!(matches!(
        stream_error(E_ACCESSDENIED, false),
        MeasureError::Backend(_)
    ));
}

#[test]
fn other_stream_errors_name_the_code() {
    assert!(matches!(
        stream_error(AUDCLNT_E_SERVICE_NOT_RUNNING, true),
        MeasureError::Backend(message) if message.contains("not running")
    ));
    assert!(matches!(
        stream_error(0x8889_0008, false),
        MeasureError::Backend(message) if message == "Windows audio error 0x88890008"
    ));
}
