//! Platform hooks. A backend crate fills in one [`Platform`] value and the
//! desktop installs it once at startup. Until then every platform query gives
//! the same Unsupported error that a platform without a backend gives.

use crate::{InputDevice, MeasureError, MeasurementBackend, PermissionStatus, PlaybackBackend};
use std::sync::OnceLock;
use std::time::Duration;

/// The functions a platform backend supplies to nf-measure.
pub struct Platform {
    /// A fresh room-measurement capture backend.
    pub measurement_backend: fn() -> Box<dyn MeasurementBackend>,
    /// A fresh sweep and noise playback backend.
    pub playback_backend: fn() -> Box<dyn PlaybackBackend>,
    pub list_input_devices: fn() -> Result<Vec<InputDevice>, MeasureError>,
    pub default_output_uid: fn() -> Result<String, MeasureError>,
    pub output_channel_count: fn(&str) -> Result<u32, MeasureError>,
    pub permission_status: fn() -> PermissionStatus,
    pub request_permission: fn(Duration) -> PermissionStatus,
}

static INSTALLED: OnceLock<&'static Platform> = OnceLock::new();

/// Install the platform backend. Only the first call takes effect; later calls
/// are ignored, so setup code may call it more than once.
pub fn install_platform(platform: &'static Platform) {
    let _ = INSTALLED.set(platform);
}

/// The installed platform, if one was installed.
pub(crate) fn installed() -> Option<&'static Platform> {
    INSTALLED.get().copied()
}
