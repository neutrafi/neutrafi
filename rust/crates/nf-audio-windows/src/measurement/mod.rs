//! Room measurement on Windows: the WASAPI backends that `nf-measure` drives.
//!
//! The pure parts build everywhere and are tested without hardware:
//! [`devices`] maps endpoints to input devices, [`privacy`] maps the microphone
//! switches, [`route`] picks channels and sets deadlines, and [`errors`] maps
//! stream HRESULTs. The WASAPI code compiles only on Windows; the maintainer
//! verifies it on hardware, and none of it runs in the tests.
//!
//! Every stream is shared mode, event driven, 32-bit float at the plan's rate.
//! Each audio thread owns its COM objects, registers with MMCSS as "Pro Audio"
//! and reports its setup result before the loops start.

pub mod align;
pub mod devices;
pub mod errors;
pub mod privacy;
pub mod route;

#[cfg(windows)]
mod backend;
#[cfg(windows)]
mod capture;
#[cfg(windows)]
mod com;
#[cfg(windows)]
mod endpoints;
#[cfg(windows)]
mod playback;
#[cfg(windows)]
mod render;
#[cfg(windows)]
mod stream;
#[cfg(windows)]
mod threads;

#[cfg(windows)]
pub use endpoints::{default_output_uid, list_input_devices, output_channel_count};

/// The Windows backends for `nf-measure`. The desktop passes this to
/// `nf_measure::install_platform` once at startup, on Windows.
#[cfg(windows)]
pub static PLATFORM: nf_measure::Platform = nf_measure::Platform {
    measurement_backend: new_measurement_backend,
    playback_backend: new_playback_backend,
    list_input_devices,
    default_output_uid,
    output_channel_count,
    permission_status: privacy::permission_status,
    request_permission: privacy::request_permission,
};

#[cfg(windows)]
fn new_measurement_backend() -> Box<dyn nf_measure::MeasurementBackend> {
    Box::new(backend::WasapiMeasurementBackend::new())
}

#[cfg(windows)]
fn new_playback_backend() -> Box<dyn nf_measure::PlaybackBackend> {
    Box::new(playback::WasapiPlaybackBackend::new())
}
