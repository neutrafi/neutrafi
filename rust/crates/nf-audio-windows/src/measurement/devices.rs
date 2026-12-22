//! Maps what Windows reports about a capture endpoint to the `InputDevice` that
//! `nf-measure` lists. Pure, so it runs on every platform.

use nf_measure::{InputDevice, TransportType};

/// What Windows reports about one active capture endpoint.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CaptureEndpoint {
    /// Endpoint ID, for example `{0.0.1.00000000}.{GUID}`.
    pub uid: String,
    /// `PKEY_Device_FriendlyName`.
    pub name: String,
    /// Channels in the shared-mode mix format.
    pub channels: u32,
    /// Sample rate of the mix format, in hertz.
    pub sample_rate: u32,
    /// `PKEY_Device_EnumeratorName`: the bus that enumerated the device.
    pub enumerator: String,
    /// Whether this is the default capture endpoint for the console role.
    pub is_default: bool,
}

/// Transport from the enumerator name: USB and Bluetooth buses, the onboard
/// audio codec as built-in, anything else unknown.
pub fn transport_from_enumerator(enumerator: &str) -> TransportType {
    let bus = enumerator.trim().to_ascii_uppercase();
    if bus == "USB" {
        TransportType::Usb
    } else if bus.starts_with("BTH") {
        // BTHENUM for classic Bluetooth, BTHLEDEVICE and BTHLEENUM for LE.
        TransportType::Bluetooth
    } else if matches!(bus.as_str(), "HDAUDIO" | "INTELAUDIO") {
        TransportType::BuiltIn
    } else {
        TransportType::Unknown
    }
}

/// The `InputDevice` for one capture endpoint. Capture endpoints have no
/// output channels, and the mix rate is the only rate Windows shares.
pub fn input_device(endpoint: &CaptureEndpoint) -> InputDevice {
    let rate = f64::from(endpoint.sample_rate);
    InputDevice {
        uid: endpoint.uid.clone(),
        name: endpoint.name.clone(),
        input_channels: endpoint.channels,
        output_channels: 0,
        transport: transport_from_enumerator(&endpoint.enumerator),
        nominal_sample_rate: rate,
        available_sample_rates: vec![rate],
        is_default: endpoint.is_default,
    }
}
