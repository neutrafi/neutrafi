//! UAC node edge cases: short replies, non-finite writes that must not reach
//! the bus, multi-channel writes and clamping of out-of-range levels.

use crate::types::DeviceError;
use crate::usb_volume::{ControlRequest, Scale, Transport, UacNode, UsbVolumeControl};
use std::time::Duration;

/// Answers every control transfer with `reply_len` bytes and records each
/// request and its payload.
struct Replies {
    reply_len: usize,
    requests: Vec<(ControlRequest, Vec<u8>)>,
}

impl Transport for Replies {
    fn control(&mut self, request: ControlRequest, data: &mut [u8]) -> Result<usize, DeviceError> {
        self.requests.push((request, data.to_vec()));
        Ok(self.reply_len)
    }

    fn sleep(&mut self, _duration: Duration) {}
}

fn node(channels: Vec<u8>, scale: Scale) -> UacNode {
    UacNode {
        entity: 12,
        selector: 0x02,
        channels,
        interface: 0,
        uac2: true,
        scale,
    }
}

#[test]
fn short_volume_reply_is_an_io_error_not_a_zero_level() {
    let linear = node(vec![1], Scale::VendorLinear);
    let mut transport = Replies {
        reply_len: 1,
        requests: Vec::new(),
    };
    let error = linear.read(&mut transport).unwrap_err();
    assert!(matches!(error, DeviceError::Io(_)));
    assert_eq!(
        error.to_string(),
        "I/O error: USB device returned a short volume reply"
    );
    assert_eq!(transport.requests.len(), 1);
}

#[test]
fn nan_is_refused_before_any_transfer_while_infinities_clamp() {
    let mut control = UsbVolumeControl::Uac(node(vec![1, 2], Scale::VendorLinear));
    let mut transport = Replies {
        reply_len: 2,
        requests: Vec::new(),
    };
    let error = control.write(&mut transport, f32::NAN).unwrap_err();
    assert_eq!(error.code(), "devices.invalid");
    assert!(transport.requests.is_empty(), "NaN reached the bus");

    // The control clamps to 0..1 before encoding, so infinities land on the ends.
    let top = control.write(&mut transport, f32::INFINITY).unwrap();
    let bottom = control.write(&mut transport, f32::NEG_INFINITY).unwrap();
    assert!((top - 1.0).abs() < 1e-6, "top {top}");
    assert_eq!(bottom, 0.0);
    assert_eq!(transport.requests.len(), 4);
}

#[test]
fn a_write_sends_the_same_little_endian_value_to_every_channel() {
    let stereo = node(vec![1, 2], Scale::VendorLinear);
    let mut transport = Replies {
        reply_len: 2,
        requests: Vec::new(),
    };
    let held = stereo.write(&mut transport, 0.5).unwrap();
    // (int16)(-32768 + 32767 * 0.5) truncates to -16384.
    let raw = (-16384_i16).to_le_bytes().to_vec();
    assert_eq!(transport.requests.len(), 2);
    assert_eq!(transport.requests[0].0.w_value, (0x02 << 8) | 1);
    assert_eq!(transport.requests[1].0.w_value, (0x02 << 8) | 2);
    assert!(transport
        .requests
        .iter()
        .all(|(_, payload)| *payload == raw));
    assert!((held - 0.5).abs() < 1e-4, "held {held}");
}

#[test]
fn out_of_range_levels_clamp_to_the_control_range() {
    let linear = node(vec![1], Scale::VendorLinear);
    let mut control = UsbVolumeControl::Uac(linear);
    let mut transport = Replies {
        reply_len: 2,
        requests: Vec::new(),
    };
    let high = control.write(&mut transport, 5.0).unwrap();
    let low = control.write(&mut transport, -3.0).unwrap();
    assert!((high - 1.0).abs() < 1e-6, "high {high}");
    assert_eq!(low, 0.0);
    let payloads: Vec<i16> = transport
        .requests
        .iter()
        .map(|(_, payload)| i16::from_le_bytes([payload[0], payload[1]]))
        .collect();
    // VendorLinear: level 1.0 maps to raw -1, level 0.0 to raw -32768.
    assert_eq!(payloads, vec![-1, -32768]);
}
