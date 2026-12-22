//! Room measurement and survey sweep playback through PipeWire. The
//! platform-neutral core is `nf-measure`; this module supplies its Linux
//! backends. The desktop installs [`PLATFORM`] once at startup. See README.md.

mod capture;
mod devices;
pub(crate) mod live;
mod map;
mod playback;
mod stream;
mod worker;

pub(crate) use map::channel_count;
use nf_measure::{
    InputDevice, MeasureError, MeasurementBackend, PermissionStatus, Platform, PlaybackBackend,
};
use std::fmt::Display;
use std::time::Duration;

/// The Linux backends for `nf-measure`. The desktop passes this to
/// `nf_measure::install_platform` once at startup, on Linux.
pub static PLATFORM: Platform = Platform {
    measurement_backend: new_measurement_backend,
    playback_backend: new_playback_backend,
    list_input_devices,
    default_output_uid: devices::default_output_uid,
    output_channel_count: devices::output_channel_count,
    permission_status,
    request_permission,
};

/// Periods that looping playback has completed since the process started.
pub fn loop_periods() -> usize {
    playback::loop_periods()
}

fn new_measurement_backend() -> Box<dyn MeasurementBackend> {
    Box::new(capture::PipeWireCapture::new())
}

fn new_playback_backend() -> Box<dyn PlaybackBackend> {
    Box::new(playback::PipeWirePlayback::new())
}

fn list_input_devices() -> Result<Vec<InputDevice>, MeasureError> {
    devices::list_input_devices()
}

/// A normal app needs no microphone permission on Linux, so access is always
/// granted. Under Flatpak the device portal decides instead; this crate does
/// not run that flow and cannot tell that access was refused (see README.md).
fn permission_status() -> PermissionStatus {
    PermissionStatus::Authorized
}

fn request_permission(_timeout: Duration) -> PermissionStatus {
    PermissionStatus::Authorized
}

/// A PipeWire failure as a backend error.
fn backend(err: impl Display) -> MeasureError {
    MeasureError::Backend(format!("PipeWire: {err}"))
}
