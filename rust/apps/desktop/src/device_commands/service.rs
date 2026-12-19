//! Device service accessor, the volume coalescer and the settings lock.

#[allow(clippy::wildcard_imports)]
use super::*;

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AppActivity {
    pub identifier: String,
    pub activity: u32,
}

#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
pub(super) fn activity_percent(peak: f32) -> u32 {
    if !peak.is_finite() || peak <= 0.0 {
        0
    } else {
        (peak.clamp(0.0, 1.0) * 100.0).round() as u32
    }
}

pub(super) fn activity_supported() -> bool {
    #[cfg(target_os = "macos")]
    {
        nf_audio_macos::exclusions_supported()
    }
    #[cfg(not(target_os = "macos"))]
    {
        cfg!(target_os = "windows")
    }
}

pub(crate) fn service() -> &'static DeviceService {
    SERVICE.get_or_init(DeviceService::default)
}

/// The coalescer worker calls this off the command thread. It is the only
/// place a volume drag becomes a CoreAudio write.
pub(super) struct BackendVolumeSink;

impl CoalesceSink for BackendVolumeSink {
    fn write(&self, uid: &str, level: f32) -> Result<(), DeviceError> {
        service().backend().set_volume(uid, level).map(|_| ())
    }
}

pub(super) fn volume_coalescer() -> &'static Coalescer<BackendVolumeSink> {
    VOLUME_COALESCER.get_or_init(|| {
        // 30 ms: fast enough to feel immediate, slow enough that a drag of
        // hundreds of events becomes a handful of property writes.
        Coalescer::new(BackendVolumeSink, Duration::from_millis(30))
    })
}

pub(super) fn settings_guard() -> std::sync::MutexGuard<'static, ()> {
    SETTINGS_LOCK
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

impl From<DeviceError> for CommandError {
    fn from(error: DeviceError) -> Self {
        CommandError::new(error.code(), error.to_string())
    }
}

// ---------------------------------------------------------------------------
// Persisted state
// ---------------------------------------------------------------------------

#[derive(Debug, thiserror::Error)]
pub(super) enum SettingsError {
    #[error("device settings I/O: {0}")]
    Io(#[from] io::Error),
    #[error("device settings JSON: {0}")]
    Json(#[from] serde_json::Error),
}

impl From<SettingsError> for CommandError {
    fn from(error: SettingsError) -> Self {
        CommandError::new("devices.settings", error.to_string())
    }
}
