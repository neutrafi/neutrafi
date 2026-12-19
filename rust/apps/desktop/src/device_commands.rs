//! Real Apps and Outputs plumbing for the Tauri shell.
//!
//! `nf-devices` owns CoreAudio. This module owns the product model the two
//! pages need: persisted routes, groups, per-output default profiles, the
//! per-app exclusion list and the saved app/ducking preferences. Every command
//! returns the same complete state shape the browser mock uses, so the React
//! layer switches between mock and host without branching its rendering.
//!
//! Everything here is macOS-first. On Windows/Linux the backend reports
//! Unsupported and the command surfaces that error instead of faking success.

use crate::profile_store::ProfileStore;
use crate::{AppState, CommandError, ProfileList};
use nf_devices::{
    AudioDevice, AudioProcess, CoalesceSink, Coalescer, DeviceError, DeviceService,
    ProcessAudioCapability, Transport,
};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashSet};
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};
use std::time::Duration;
use tauri::{AppHandle, Emitter, Manager, State};

pub(crate) const DEVICE_EVENT: &str = "device://changed";
const APPS_EVENT: &str = "apps://changed";

static SERVICE: OnceLock<DeviceService> = OnceLock::new();
static SETTINGS_LOCK: Mutex<()> = Mutex::new(());
static WATCHER: OnceLock<()> = OnceLock::new();
static VOLUME_COALESCER: OnceLock<Coalescer<BackendVolumeSink>> = OnceLock::new();
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AppActivity {
    pub identifier: String,
    pub activity: u32,
}

#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
fn activity_percent(peak: f32) -> u32 {
    if !peak.is_finite() || peak <= 0.0 {
        0
    } else {
        (peak.clamp(0.0, 1.0) * 100.0).round() as u32
    }
}

fn activity_supported() -> bool {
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
struct BackendVolumeSink;

impl CoalesceSink for BackendVolumeSink {
    fn write(&self, uid: &str, level: f32) -> Result<(), DeviceError> {
        service().backend().set_volume(uid, level).map(|_| ())
    }
}

fn volume_coalescer() -> &'static Coalescer<BackendVolumeSink> {
    VOLUME_COALESCER.get_or_init(|| {
        // 30 ms: fast enough to feel immediate, slow enough that a drag of
        // hundreds of events becomes a handful of property writes.
        Coalescer::new(BackendVolumeSink, Duration::from_millis(30))
    })
}

fn settings_guard() -> std::sync::MutexGuard<'static, ()> {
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
enum SettingsError {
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

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct StoredRoute {
    id: String,
    name: String,
    device_id: String,
    left_channel: u32,
    right_channel: u32,
    mode: String,
    trim_db: f64,
    balance: i32,
    #[serde(default, flatten)]
    extra: BTreeMap<String, serde_json::Value>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct StoredDestination {
    route_id: String,
    muted: bool,
    trim_db: f64,
    #[serde(default, flatten)]
    extra: BTreeMap<String, serde_json::Value>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct StoredGroup {
    id: String,
    name: String,
    sample_rate: f64,
    destinations: Vec<StoredDestination>,
    playing: bool,
    /// Why playback stopped on its own, or which destinations a degraded
    /// group left out. Cleared by the next Play or Stop.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    notice: Option<String>,
    #[serde(default, flatten)]
    extra: BTreeMap<String, serde_json::Value>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
struct DeviceSettings {
    routes: Vec<StoredRoute>,
    groups: Vec<StoredGroup>,
    device_profiles: BTreeMap<String, Option<String>>,
    active_route_id: Option<String>,
    ab_pair: Vec<String>,
    /// Software volume `0.0..=1.0` for outputs without hardware volume.
    #[serde(default = "unity_level")]
    software_volume: f32,
    /// The build the Accessibility prompt was last shown for. A rebuild gets a
    /// new code signature, which loses the grant, so each build may prompt once.
    #[serde(default)]
    media_keys_prompted_build: Option<String>,
    /// The login item value Neutrafi last applied. A user switching it off in
    /// the system settings must not get it switched on again at each start.
    #[serde(default)]
    launch_at_login_applied: Option<bool>,
}

fn unity_level() -> f32 {
    1.0
}

impl Default for DeviceSettings {
    fn default() -> Self {
        Self {
            routes: Vec::new(),
            groups: Vec::new(),
            device_profiles: BTreeMap::new(),
            active_route_id: None,
            ab_pair: Vec::new(),
            software_volume: unity_level(),
            media_keys_prompted_build: None,
            launch_at_login_applied: None,
        }
    }
}

impl DeviceSettings {
    fn load(path: &Path) -> Result<Self, SettingsError> {
        match fs::read_to_string(path) {
            Ok(text) => match serde_json::from_str(&text) {
                Ok(settings) => Ok(settings),
                Err(error) => {
                    tracing::warn!(
                        "device settings {} are unreadable ({error}); using defaults",
                        path.display()
                    );
                    Ok(Self::default())
                }
            },
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(Self::default()),
            Err(error) => Err(SettingsError::Io(error)),
        }
    }

    fn save(&self, path: &Path) -> Result<(), SettingsError> {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)?;
        }
        let text = serde_json::to_string_pretty(self)?;
        let temporary = path.with_extension("json.tmp");
        fs::write(&temporary, format!("{text}\n"))?;
        match fs::rename(&temporary, path) {
            Ok(()) => Ok(()),
            Err(error) => {
                // Windows does not replace an existing file with rename.
                if path.exists() {
                    fs::remove_file(path)?;
                    fs::rename(&temporary, path)?;
                    Ok(())
                } else {
                    Err(SettingsError::Io(error))
                }
            }
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct StoredAppLevel {
    identifier: String,
    name: String,
    level: u32,
    muted: bool,
    #[serde(default, flatten)]
    extra: BTreeMap<String, serde_json::Value>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
struct AppsSettings {
    apps: Vec<StoredAppLevel>,
}

impl AppsSettings {
    fn load(path: &Path) -> Result<Self, SettingsError> {
        match fs::read_to_string(path) {
            Ok(text) => match serde_json::from_str(&text) {
                Ok(settings) => Ok(settings),
                Err(error) => {
                    tracing::warn!(
                        "app settings {} are unreadable ({error}); using defaults",
                        path.display()
                    );
                    Ok(Self::default())
                }
            },
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(Self::default()),
            Err(error) => Err(SettingsError::Io(error)),
        }
    }

    fn save(&self, path: &Path) -> Result<(), SettingsError> {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)?;
        }
        let text = serde_json::to_string_pretty(self)?;
        let temporary = path.with_extension("json.tmp");
        fs::write(&temporary, format!("{text}\n"))?;
        match fs::rename(&temporary, path) {
            Ok(()) => Ok(()),
            Err(error) => {
                if path.exists() {
                    fs::remove_file(path)?;
                    fs::rename(&temporary, path)?;
                    Ok(())
                } else {
                    Err(SettingsError::Io(error))
                }
            }
        }
    }
}

fn database_dir(app: &AppHandle) -> Result<PathBuf, CommandError> {
    app.path()
        .app_data_dir()
        .map(|root| root.join("devices"))
        .map_err(|error| CommandError::internal(format!("app data directory: {error}")))
}

fn device_settings_path(app: &AppHandle) -> Result<PathBuf, CommandError> {
    Ok(database_dir(app)?.join("state.json"))
}

fn apps_settings_path(app: &AppHandle) -> Result<PathBuf, CommandError> {
    Ok(database_dir(app)?.join("apps.json"))
}

// ---------------------------------------------------------------------------
// UI-facing output model
// ---------------------------------------------------------------------------

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DeviceCapabilities {
    volume: bool,
    mute: bool,
    sample_rate: bool,
    default_output: bool,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UiDevice {
    id: String,
    name: String,
    kind: String,
    transport: String,
    sample_rate: f64,
    volume: String,
    connected: bool,
    channels: u32,
    default_profile_id: Option<String>,
    volume_level: Option<f32>,
    volume_writable: bool,
    mute_writable: bool,
    muted: bool,
    sample_rates: Vec<f64>,
    default_output: bool,
    capabilities: DeviceCapabilities,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UiRoute {
    id: String,
    name: String,
    device_id: String,
    left_channel: u32,
    right_channel: u32,
    mode: String,
    trim_db: f64,
    balance: i32,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    unavailable: bool,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UiDestination {
    route_id: String,
    muted: bool,
    trim_db: f64,
}

#[derive(Debug, Clone, Copy, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RateMismatch {
    rates: [f64; 2],
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UiGroup {
    id: String,
    name: String,
    sample_rate: f64,
    destinations: Vec<UiDestination>,
    playing: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    error: Option<RateMismatch>,
    #[serde(skip_serializing_if = "Option::is_none")]
    notice: Option<String>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ProfileChoice {
    id: String,
    name: String,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct OutputCapabilities {
    default_output: bool,
    sample_rate_change: bool,
    volume: bool,
    mute: bool,
    groups: bool,
    group_playback: bool,
    notifications: bool,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct OutputsState {
    platform: &'static str,
    devices: Vec<UiDevice>,
    routes: Vec<UiRoute>,
    groups: Vec<UiGroup>,
    profiles: Vec<ProfileChoice>,
    active_output_id: Option<String>,
    active_route_id: Option<String>,
    ab_pair: Vec<String>,
    follow_system_output: bool,
    fallback: String,
    priority: Vec<crate::config::PriorityOutput>,
    return_when_reappears: bool,
    survey_active: bool,
    capabilities: OutputCapabilities,
}

impl OutputsState {
    /// The active default output's id and name, when one is connected.
    pub(crate) fn active_output(&self) -> Option<(String, String)> {
        let id = self.active_output_id.as_deref()?;
        let device = self.devices.iter().find(|device| device.id == id)?;
        Some((device.id.clone(), device.name.clone()))
    }

    /// Connected output devices in backend listing order.
    pub(crate) fn connected_outputs(&self) -> Vec<(String, String)> {
        self.devices
            .iter()
            .filter(|device| device.kind == "output" && device.connected)
            .map(|device| (device.id.clone(), device.name.clone()))
            .collect()
    }
}

// ---------------------------------------------------------------------------
// UI-facing app model
// ---------------------------------------------------------------------------

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UiAppLevel {
    id: String,
    name: String,
    identifier: String,
    initial: String,
    color: String,
    level: u32,
    muted: bool,
    status: String,
    activity: u32,
    playing: bool,
    pinned: bool,
    changed: bool,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UiExclusion {
    id: String,
    name: String,
    identifier: String,
    /// `applied`, `not-running`, or `unsupported`.
    status: String,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UiRunningApp {
    name: String,
    identifier: String,
    initial: String,
    color: String,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AppsCapabilities {
    per_app_volume: bool,
    per_app_mute: bool,
    list_processes: bool,
    exclusions: bool,
    exclusions_applied: bool,
    ducking: bool,
    activity_meter: bool,
    system_mixer: bool,
    max_level: u32,
    detail: Option<String>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AppsState {
    platform: &'static str,
    permission: &'static str,
    processing_enabled: bool,
    ducking_enabled: bool,
    duck_level: u32,
    apps: Vec<UiAppLevel>,
    hidden_apps: Vec<UiAppLevel>,
    exclusions: Vec<UiExclusion>,
    running_apps: Vec<UiRunningApp>,
    capabilities: AppsCapabilities,
}

impl AppsState {
    /// Listed app rows as `(identifier, name, level, muted, status)`.
    pub(crate) fn saved_apps(&self) -> Vec<(String, String, u32, bool, String)> {
        self.apps.iter().map(app_row).collect()
    }

    pub(crate) fn hidden_apps(&self) -> Vec<(String, String, u32, bool, String)> {
        self.hidden_apps.iter().map(app_row).collect()
    }

    /// `(per-app volume, per-app mute, unsupported detail)`.
    pub(crate) fn capability_summary(&self) -> (bool, bool, Option<String>) {
        (
            self.capabilities.per_app_volume,
            self.capabilities.per_app_mute,
            self.capabilities.detail.clone(),
        )
    }
}

const APP_COLORS: [&str; 7] = [
    "#2F4A63", "#24453A", "#4A2733", "#2B3D52", "#4A3826", "#3C3A55", "#55402A",
];

fn app_color(index: usize) -> &'static str {
    APP_COLORS[index % APP_COLORS.len()]
}

fn app_row(app: &UiAppLevel) -> (String, String, u32, bool, String) {
    (
        app.identifier.clone(),
        app.name.clone(),
        app.level,
        app.muted,
        app.status.clone(),
    )
}

pub(crate) fn transport_label(transport: Transport) -> &'static str {
    match transport {
        Transport::BuiltIn => "builtin",
        Transport::Usb => "usb",
        Transport::Bluetooth => "bluetooth",
        Transport::Virtual => "virtual",
        Transport::Aggregate => "aggregate",
        Transport::Hdmi => "hdmi",
        Transport::DisplayPort => "displayPort",
        Transport::AirPlay => "airPlay",
        Transport::Thunderbolt => "thunderbolt",
        Transport::FireWire => "firewire",
        Transport::Pci => "pci",
        Transport::Unknown => "unknown",
    }
}

fn slug(value: &str) -> String {
    let mut output = String::new();
    for character in value.chars() {
        if character.is_ascii_alphanumeric() {
            output.push(character.to_ascii_lowercase());
        } else if !output.ends_with('-') {
            output.push('-');
        }
    }
    let trimmed = output.trim_matches('-');
    if trimmed.is_empty() {
        "item".to_string()
    } else {
        trimmed.chars().take(40).collect()
    }
}

fn unique_id(prefix: &str, base: &str, existing: impl Iterator<Item = String>) -> String {
    let used: HashSet<String> = existing.collect();
    let stem = format!("{prefix}-{}", slug(base));
    if !used.contains(&stem) {
        return stem;
    }
    for suffix in 2..10_000 {
        let candidate = format!("{stem}-{suffix}");
        if !used.contains(&candidate) {
            return candidate;
        }
    }
    format!("{stem}-{}", std::process::id())
}

fn output_device<'a>(devices: &'a [AudioDevice], uid: &str) -> Option<&'a AudioDevice> {
    devices
        .iter()
        .find(|device| device.uid == uid && device.is_output())
}

fn route_unavailable(route: &StoredRoute, devices: &[AudioDevice]) -> bool {
    let Some(device) = output_device(devices, &route.device_id) else {
        return true;
    };
    if !device.alive || device.output_channels < 2 {
        return true;
    }
    route.left_channel < 1
        || route.right_channel < 1
        || route.left_channel > device.output_channels
        || route.right_channel > device.output_channels
        || route.left_channel == route.right_channel
}

fn default_route_for<'a>(
    routes: &'a [StoredRoute],
    devices: &[AudioDevice],
    uid: &str,
) -> Option<&'a StoredRoute> {
    routes
        .iter()
        .find(|route| route.device_id == uid && !route_unavailable(route, devices))
}

fn route_with_id<'a>(routes: &'a [StoredRoute], id: &str) -> Option<&'a StoredRoute> {
    routes.iter().find(|route| route.id == id)
}

fn seed_routes(settings: &mut DeviceSettings, devices: &[AudioDevice]) {
    if !settings.routes.is_empty() {
        return;
    }
    let mut existing = HashSet::new();
    for device in devices
        .iter()
        .filter(|device| device.is_output() && device.alive && device.output_channels >= 2)
    {
        let id = unique_id("route", &device.uid, existing.iter().cloned());
        existing.insert(id.clone());
        settings.routes.push(StoredRoute {
            id,
            name: format!("{} 1-2", device.name),
            device_id: device.uid.clone(),
            left_channel: 1,
            right_channel: 2,
            mode: "stereo".to_string(),
            trim_db: 0.0,
            balance: 0,
            extra: BTreeMap::new(),
        });
    }
}

fn seed_route_for_device(
    settings: &mut DeviceSettings,
    device: &AudioDevice,
) -> Result<String, CommandError> {
    if device.output_channels < 2 {
        return Err(CommandError::new(
            "outputs.route_unavailable",
            format!(
                "{} exposes {} output channel(s); a stereo route needs two.",
                device.name, device.output_channels
            ),
        ));
    }
    if let Some(route) = settings
        .routes
        .iter()
        .find(|route| route.device_id == device.uid)
    {
        return Ok(route.id.clone());
    }
    let id = unique_id(
        "route",
        &device.uid,
        settings.routes.iter().map(|r| r.id.clone()),
    );
    settings.routes.push(StoredRoute {
        id: id.clone(),
        name: format!("{} 1-2", device.name),
        device_id: device.uid.clone(),
        left_channel: 1,
        right_channel: 2,
        mode: "stereo".to_string(),
        trim_db: 0.0,
        balance: 0,
        extra: BTreeMap::new(),
    });
    Ok(id)
}

fn profile_choices(profiles: &ProfileStore) -> Result<Vec<ProfileChoice>, CommandError> {
    let list: ProfileList = profiles.list()?;
    Ok(list
        .profiles
        .into_iter()
        .map(|summary| ProfileChoice {
            id: summary.id,
            name: summary.name,
        })
        .collect())
}

fn activate_device_profile(
    profiles: &ProfileStore,
    settings: &mut DeviceSettings,
    device_uid: &str,
) -> Result<(), CommandError> {
    let profile_id = settings.device_profiles.get(device_uid).cloned().flatten();
    let Some(profile_id) = profile_id else {
        return Ok(());
    };
    match profiles.activate(&profile_id) {
        Ok(_) => Ok(()),
        Err(crate::profile_store::StoreError::NotFound(_)) => {
            // A profile deleted since it was bound must not block audio.
            settings.device_profiles.remove(device_uid);
            Ok(())
        }
        Err(error) => Err(error.into()),
    }
}

fn apply_route_id(
    service: &DeviceService,
    settings: &mut DeviceSettings,
    profiles: &ProfileStore,
    route_id: &str,
) -> Result<(), CommandError> {
    let route = route_with_id(&settings.routes, route_id)
        .cloned()
        .ok_or_else(|| {
            CommandError::new("outputs.route_not_found", "That route no longer exists.")
        })?;
    let devices = service.backend().list_devices()?;
    if route_unavailable(&route, &devices) {
        return Err(CommandError::new(
            "outputs.route_unavailable",
            "Device not connected. Rebind this route first.",
        ));
    }
    service.backend().set_default_output(&route.device_id)?;
    settings.active_route_id = Some(route.id);
    activate_device_profile(profiles, settings, &route.device_id)?;
    Ok(())
}

fn build_outputs_state(
    service: &DeviceService,
    settings: &mut DeviceSettings,
    profiles: &ProfileStore,
    outputs_config: &crate::config::OutputsConfig,
) -> Result<OutputsState, CommandError> {
    let backend = service.backend();
    let devices = backend.list_devices()?;
    let mut default_output = backend.default_output_uid()?;
    let first_output = devices
        .iter()
        .find(|device| device.is_output() && device.alive)
        .map(|device| device.uid.clone());
    if default_output
        .as_deref()
        .and_then(|uid| output_device(&devices, uid))
        .is_none_or(|device| !device.alive)
    {
        default_output = first_output.clone();
    }

    seed_routes(settings, &devices);

    if settings
        .active_route_id
        .as_deref()
        .and_then(|id| route_with_id(&settings.routes, id))
        .is_none_or(|route| route_unavailable(route, &devices))
    {
        let next = default_output
            .as_deref()
            .and_then(|uid| default_route_for(&settings.routes, &devices, uid))
            .or_else(|| {
                settings
                    .routes
                    .iter()
                    .find(|route| !route_unavailable(route, &devices))
            })
            .or_else(|| settings.routes.first())
            .map(|route| route.id.clone());
        settings.active_route_id = next;
    }

    let profiles = profile_choices(profiles)?;
    let ui_devices = devices
        .iter()
        .map(|device| {
            let volume = device
                .volume
                .as_ref()
                .map(|volume| {
                    if volume.writable {
                        "hardware".to_string()
                    } else {
                        "read-only".to_string()
                    }
                })
                .unwrap_or_else(|| "none".to_string());
            let capabilities = DeviceCapabilities {
                volume: device.volume.as_ref().is_some_and(|volume| volume.writable),
                mute: device.mute.as_ref().is_some_and(|mute| mute.writable),
                sample_rate: cfg!(target_os = "macos")
                    && device.is_output()
                    && !device.available_sample_rates.is_empty(),
                default_output: device.is_output() && device.alive,
            };
            UiDevice {
                id: device.uid.clone(),
                name: device.name.clone(),
                kind: if device.is_output() {
                    "output".to_string()
                } else {
                    "input".to_string()
                },
                transport: transport_label(device.transport).to_string(),
                sample_rate: device.nominal_sample_rate,
                volume,
                connected: device.alive,
                channels: if device.is_output() {
                    device.output_channels
                } else {
                    device.input_channels
                },
                default_profile_id: settings.device_profiles.get(&device.uid).cloned().flatten(),
                volume_level: device.volume.as_ref().map(|volume| volume.level),
                volume_writable: device.volume.as_ref().is_some_and(|volume| volume.writable),
                mute_writable: device.mute.as_ref().is_some_and(|mute| mute.writable),
                muted: device.mute.as_ref().is_some_and(|mute| mute.muted),
                sample_rates: device.available_sample_rates.clone(),
                default_output: default_output.as_deref() == Some(device.uid.as_str()),
                capabilities,
            }
        })
        .collect();

    let ui_routes = settings
        .routes
        .iter()
        .map(|route| UiRoute {
            id: route.id.clone(),
            name: route.name.clone(),
            device_id: route.device_id.clone(),
            left_channel: route.left_channel,
            right_channel: route.right_channel,
            mode: route.mode.clone(),
            trim_db: route.trim_db,
            balance: route.balance,
            unavailable: route_unavailable(route, &devices),
        })
        .collect();

    let ui_groups = settings
        .groups
        .iter()
        .map(|group| {
            let rates: Vec<f64> = group
                .destinations
                .iter()
                .filter_map(|destination| {
                    let route = route_with_id(&settings.routes, &destination.route_id)?;
                    output_device(&devices, &route.device_id)
                        .map(|device| device.nominal_sample_rate)
                })
                .collect();
            let error = rates
                .iter()
                .find(|rate| (**rate - rates[0]).abs() >= 0.5)
                .map(|other| RateMismatch {
                    rates: [rates[0], *other],
                });
            UiGroup {
                id: group.id.clone(),
                name: group.name.clone(),
                sample_rate: group.sample_rate,
                destinations: group
                    .destinations
                    .iter()
                    .map(|destination| UiDestination {
                        route_id: destination.route_id.clone(),
                        muted: destination.muted,
                        // Trims only attenuate; an older saved boost plays at unity.
                        trim_db: destination.trim_db.min(0.0),
                    })
                    .collect(),
                playing: group.playing,
                error,
                notice: group.notice.clone(),
            }
        })
        .collect();

    let capabilities = OutputCapabilities {
        default_output: true,
        sample_rate_change: cfg!(target_os = "macos"),
        volume: devices
            .iter()
            .any(|device| device.volume.as_ref().is_some_and(|volume| volume.writable)),
        mute: devices
            .iter()
            .any(|device| device.mute.as_ref().is_some_and(|mute| mute.writable)),
        groups: cfg!(target_os = "macos"),
        // Experimental: one private aggregate drives every destination.
        group_playback: cfg!(target_os = "macos"),
        notifications: cfg!(target_os = "macos"),
    };

    Ok(OutputsState {
        platform: service.platform().as_str(),
        devices: ui_devices,
        routes: ui_routes,
        groups: ui_groups,
        profiles,
        active_output_id: default_output,
        active_route_id: settings.active_route_id.clone(),
        ab_pair: settings.ab_pair.clone(),
        follow_system_output: outputs_config.follow_system_output,
        fallback: outputs_config.fallback.as_str().to_string(),
        priority: outputs_config.priority.clone(),
        return_when_reappears: outputs_config.return_when_reappears,
        survey_active: false,
        capabilities,
    })
}

// ---------------------------------------------------------------------------
// Output commands
// ---------------------------------------------------------------------------

/// Next or previous connected output id in listed order, wrapping around.
/// When `current` is not in the list, next starts at the first item and
/// previous at the last.
pub(crate) fn neighbor_output(
    outputs: &[(String, String)],
    current: Option<&str>,
    delta: i32,
) -> Option<String> {
    if outputs.is_empty() {
        return None;
    }
    let len = outputs.len() as i32;
    let index = current
        .and_then(|id| outputs.iter().position(|(item_id, _)| item_id == id))
        .map(|index| index as i32);
    let next = match index {
        Some(index) => (index + delta).rem_euclid(len),
        None if delta >= 0 => 0,
        None => len - 1,
    };
    outputs.get(next as usize).map(|(id, _)| id.clone())
}

async fn output_command<F>(
    app: AppHandle,
    profiles: State<'_, ProfileStore>,
    change: F,
) -> Result<OutputsState, CommandError>
where
    F: FnOnce(&DeviceService, &mut DeviceSettings, &ProfileStore) -> Result<(), CommandError>
        + Send
        + 'static,
{
    output_command_with_store(app, profiles.inner().clone(), change).await
}

fn finish_output_change<F>(
    app: &AppHandle,
    profiles: &ProfileStore,
    change: F,
) -> Result<OutputsState, CommandError>
where
    F: FnOnce(&DeviceService, &mut DeviceSettings, &ProfileStore) -> Result<(), CommandError>,
{
    let path = device_settings_path(app)?;
    let config = crate::config::manager(app);
    let _guard = settings_guard();
    let outputs_config = config.config().outputs;
    let mut settings = DeviceSettings::load(&path)?;
    change(service(), &mut settings, profiles)?;
    reconcile_group_playback(app, service(), &mut settings);
    let state = build_outputs_state(service(), &mut settings, profiles, &outputs_config)?;
    settings.save(&path)?;
    Ok(state)
}

async fn output_command_with_store<F>(
    app: AppHandle,
    profiles: ProfileStore,
    change: F,
) -> Result<OutputsState, CommandError>
where
    F: FnOnce(&DeviceService, &mut DeviceSettings, &ProfileStore) -> Result<(), CommandError>
        + Send
        + 'static,
{
    tauri::async_runtime::spawn_blocking(move || finish_output_change(&app, &profiles, change))
        .await
        .map_err(|error| CommandError::internal(format!("device worker failed: {error}")))?
}

pub(crate) async fn outputs_state_for(
    app: AppHandle,
    profiles: ProfileStore,
) -> Result<OutputsState, CommandError> {
    output_command_with_store(app, profiles, |_, _, _| Ok(())).await
}

#[tauri::command]
pub async fn outputs_state(
    app: AppHandle,
    profiles: State<'_, ProfileStore>,
) -> Result<OutputsState, CommandError> {
    outputs_state_for(app, profiles.inner().clone()).await
}

fn select_output_in_change(
    service: &DeviceService,
    settings: &mut DeviceSettings,
    profiles: &ProfileStore,
    id: &str,
) -> Result<(), CommandError> {
    let devices = service.backend().list_devices()?;
    let device = output_device(&devices, id)
        .ok_or_else(|| {
            CommandError::new("outputs.device_not_found", "That output is not connected.")
        })?
        .clone();
    if !device.alive {
        return Err(CommandError::new(
            "outputs.device_missing",
            "That output is disconnected.",
        ));
    }
    service.backend().set_default_output(&device.uid)?;
    let route_id = seed_route_for_device(settings, &device)?;
    settings.active_route_id = Some(route_id);
    activate_device_profile(profiles, settings, &device.uid)?;
    Ok(())
}

/// Select an output on the current thread, on the same path as the Outputs
/// page and the phone's `switch_output`. Blocking.
pub(crate) fn select_output_blocking(
    app: &AppHandle,
    profiles: ProfileStore,
    id: String,
) -> Result<OutputsState, CommandError> {
    let state = finish_output_change(app, &profiles, move |service, settings, profiles| {
        select_output_in_change(service, settings, profiles, &id)
    })?;
    crate::output_fallback::user_chose(app);
    Ok(state)
}

pub(crate) async fn select_output(
    app: AppHandle,
    profiles: ProfileStore,
    id: String,
) -> Result<OutputsState, CommandError> {
    tauri::async_runtime::spawn_blocking(move || select_output_blocking(&app, profiles, id))
        .await
        .map_err(|error| CommandError::internal(format!("device worker failed: {error}")))?
}

/// Automatic fallback switch: same output path without counting as a user choice.
pub(crate) async fn select_output_automatic(
    app: AppHandle,
    profiles: ProfileStore,
    id: String,
) -> Result<OutputsState, CommandError> {
    output_command_with_store(app, profiles, move |service, settings, profiles| {
        select_output_in_change(service, settings, profiles, &id)
    })
    .await
}

pub(crate) async fn step_output(
    app: AppHandle,
    profiles: ProfileStore,
    forward: bool,
) -> Result<OutputsState, CommandError> {
    let state =
        output_command_with_store(app.clone(), profiles, move |service, settings, profiles| {
            let devices = service.backend().list_devices()?;
            let connected: Vec<(String, String)> = devices
                .iter()
                .filter(|device| device.is_output() && device.alive)
                .map(|device| (device.uid.clone(), device.name.clone()))
                .collect();
            if connected.is_empty() {
                return Err(CommandError::new(
                    "outputs.none_connected",
                    "No output is connected.",
                ));
            }
            let current = service
                .backend()
                .default_output_uid()
                .ok()
                .flatten()
                .filter(|uid| connected.iter().any(|(id, _)| id == uid))
                .or_else(|| connected.first().map(|(id, _)| id.clone()));
            let target =
                neighbor_output(&connected, current.as_deref(), if forward { 1 } else { -1 })
                    .ok_or_else(|| {
                        CommandError::new("outputs.none_connected", "No output is connected.")
                    })?;
            select_output_in_change(service, settings, profiles, &target)
        })
        .await?;
    crate::output_fallback::user_chose(&app);
    Ok(state)
}

#[tauri::command]
pub async fn outputs_select_device(
    app: AppHandle,
    profiles: State<'_, ProfileStore>,
    id: String,
) -> Result<OutputsState, CommandError> {
    select_output(app, profiles.inner().clone(), id).await
}

#[tauri::command]
pub async fn outputs_set_default_profile(
    app: AppHandle,
    profiles: State<'_, ProfileStore>,
    device_id: String,
    profile_id: Option<String>,
) -> Result<OutputsState, CommandError> {
    output_command(app, profiles, move |service, settings, profiles| {
        let devices = service.backend().list_devices()?;
        if output_device(&devices, &device_id).is_none() {
            return Err(CommandError::new(
                "outputs.device_not_found",
                "That output is not connected.",
            ));
        }
        match profile_id {
            Some(profile_id) => {
                profiles.get(&profile_id)?;
                settings
                    .device_profiles
                    .insert(device_id.clone(), Some(profile_id.clone()));
                if service.backend().default_output_uid()?.as_deref() == Some(device_id.as_str()) {
                    profiles.activate(&profile_id)?;
                }
            }
            None => {
                settings.device_profiles.remove(&device_id);
            }
        }
        Ok(())
    })
    .await
}

async fn save_outputs_pref(
    app: AppHandle,
    profiles: State<'_, ProfileStore>,
    change: impl FnOnce(&mut crate::config::OutputsConfig),
) -> Result<OutputsState, CommandError> {
    let manager = crate::config::manager(&app);
    let mut outputs = manager.config().outputs;
    change(&mut outputs);
    crate::config::save_section(&app, "outputs", &outputs)?;
    output_command(app, profiles, |_, _, _| Ok(())).await
}

#[tauri::command]
pub async fn outputs_set_follow_system(
    app: AppHandle,
    profiles: State<'_, ProfileStore>,
    enabled: bool,
) -> Result<OutputsState, CommandError> {
    let state = save_outputs_pref(app, profiles, move |outputs| {
        outputs.follow_system_output = enabled;
    })
    .await?;
    crate::output_fallback::follow_system_changed(enabled);
    Ok(state)
}

#[tauri::command]
pub async fn outputs_set_fallback(
    app: AppHandle,
    profiles: State<'_, ProfileStore>,
    policy: String,
) -> Result<OutputsState, CommandError> {
    let fallback = match policy.as_str() {
        "system" => crate::config::FallbackPolicy::System,
        "priority" => crate::config::FallbackPolicy::Priority,
        "builtin" => crate::config::FallbackPolicy::Builtin,
        "previous" => crate::config::FallbackPolicy::Previous,
        "silence" => crate::config::FallbackPolicy::Silence,
        _ => {
            return Err(CommandError::new(
                "outputs.fallback_invalid",
                "Unknown fallback policy.",
            ));
        }
    };
    save_outputs_pref(app, profiles, move |outputs| {
        outputs.fallback = fallback;
    })
    .await
}

#[tauri::command]
pub async fn outputs_set_priority(
    app: AppHandle,
    profiles: State<'_, ProfileStore>,
    priority: Vec<crate::config::PriorityOutput>,
) -> Result<OutputsState, CommandError> {
    save_outputs_pref(app, profiles, move |outputs| {
        outputs.priority = priority;
    })
    .await
}

#[tauri::command]
pub async fn outputs_set_return_when_reappears(
    app: AppHandle,
    profiles: State<'_, ProfileStore>,
    enabled: bool,
) -> Result<OutputsState, CommandError> {
    save_outputs_pref(app, profiles, move |outputs| {
        outputs.return_when_reappears = enabled;
    })
    .await
}

#[tauri::command]
pub async fn outputs_change_sample_rate(
    app: AppHandle,
    profiles: State<'_, ProfileStore>,
    device_id: String,
    rate: f64,
) -> Result<OutputsState, CommandError> {
    output_command(app, profiles, move |service, _, _| {
        if !cfg!(target_os = "macos") {
            return Err(CommandError::new(
                "outputs.sample_rate_unsupported",
                "Change this in the OS sound settings.",
            ));
        }
        let devices = service.backend().list_devices()?;
        let device = output_device(&devices, &device_id).ok_or_else(|| {
            CommandError::new("outputs.device_not_found", "That output is not connected.")
        })?;
        if !device.alive {
            return Err(CommandError::new(
                "outputs.device_missing",
                "That output is disconnected.",
            ));
        }
        if !device
            .available_sample_rates
            .iter()
            .any(|candidate| (candidate - rate).abs() < 0.5)
        {
            return Err(CommandError::new(
                "outputs.sample_rate_invalid",
                "That sample rate is not supported by this device.",
            ));
        }
        service.backend().set_sample_rate(&device_id, rate)?;
        Ok(())
    })
    .await
}

#[tauri::command]
pub async fn outputs_set_active_route(
    app: AppHandle,
    profiles: State<'_, ProfileStore>,
    id: String,
) -> Result<OutputsState, CommandError> {
    let state = output_command(app.clone(), profiles, move |service, settings, profiles| {
        apply_route_id(service, settings, profiles, &id)
    })
    .await?;
    crate::output_fallback::user_chose(&app);
    Ok(state)
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RouteDraft {
    pub id: Option<String>,
    pub name: String,
    pub device_id: String,
    pub left_channel: u32,
    pub right_channel: u32,
    pub mode: String,
    pub trim_db: f64,
    pub balance: i32,
}

fn validate_route(draft: &RouteDraft, devices: &[AudioDevice]) -> Result<(), CommandError> {
    if draft.name.trim().is_empty() {
        return Err(CommandError::new(
            "outputs.route_name_required",
            "Give the route a name.",
        ));
    }
    let device = output_device(devices, &draft.device_id).ok_or_else(|| {
        CommandError::new("outputs.device_not_found", "That output is not connected.")
    })?;
    if !device.alive {
        return Err(CommandError::new(
            "outputs.device_missing",
            "That output is disconnected.",
        ));
    }
    if draft.left_channel < 1
        || draft.right_channel < 1
        || draft.left_channel > device.output_channels
        || draft.right_channel > device.output_channels
    {
        return Err(CommandError::new(
            "outputs.route_channel_invalid",
            "Those channels are not on this device.",
        ));
    }
    if draft.left_channel == draft.right_channel {
        return Err(CommandError::new(
            "outputs.route_channels_equal",
            "Choose different channels for left and right.",
        ));
    }
    if !matches!(
        draft.mode.as_str(),
        "stereo" | "swap" | "mono" | "left" | "right"
    ) {
        return Err(CommandError::new(
            "outputs.route_mode_invalid",
            "Unknown channel mode.",
        ));
    }
    Ok(())
}

#[tauri::command]
pub async fn outputs_save_route(
    app: AppHandle,
    profiles: State<'_, ProfileStore>,
    draft: RouteDraft,
) -> Result<OutputsState, CommandError> {
    output_command(app, profiles, move |service, settings, profiles| {
        let devices = service.backend().list_devices()?;
        validate_route(&draft, &devices)?;
        let trim_db = (draft.trim_db.clamp(-24.0, 12.0) * 10.0).round() / 10.0;
        let balance = draft.balance.clamp(-50, 50);
        let route_id = match draft.id {
            Some(id) => {
                let route = settings
                    .routes
                    .iter_mut()
                    .find(|route| route.id == id)
                    .ok_or_else(|| {
                        CommandError::new("outputs.route_not_found", "That route no longer exists.")
                    })?;
                route.name = draft.name.trim().to_string();
                route.device_id = draft.device_id;
                route.left_channel = draft.left_channel;
                route.right_channel = draft.right_channel;
                route.mode = draft.mode;
                route.trim_db = trim_db;
                route.balance = balance;
                id
            }
            None => {
                let id = unique_id(
                    "route",
                    &draft.name,
                    settings.routes.iter().map(|route| route.id.clone()),
                );
                settings.routes.push(StoredRoute {
                    id: id.clone(),
                    name: draft.name.trim().to_string(),
                    device_id: draft.device_id,
                    left_channel: draft.left_channel,
                    right_channel: draft.right_channel,
                    mode: draft.mode,
                    trim_db,
                    balance,
                    extra: BTreeMap::new(),
                });
                id
            }
        };
        if settings.active_route_id.as_deref() == Some(route_id.as_str()) {
            apply_route_id(service, settings, profiles, &route_id)?;
        }
        Ok(())
    })
    .await
}

#[tauri::command]
pub async fn outputs_delete_route(
    app: AppHandle,
    profiles: State<'_, ProfileStore>,
    id: String,
) -> Result<OutputsState, CommandError> {
    output_command(app, profiles, move |service, settings, profiles| {
        if settings.routes.len() <= 1 {
            return Err(CommandError::new(
                "outputs.last_route",
                "The last route cannot be deleted.",
            ));
        }
        if route_with_id(&settings.routes, &id).is_none() {
            return Err(CommandError::new(
                "outputs.route_not_found",
                "That route no longer exists.",
            ));
        }
        settings.routes.retain(|route| route.id != id);
        settings.ab_pair.retain(|route| route != &id);
        for group in &mut settings.groups {
            group
                .destinations
                .retain(|destination| destination.route_id != id);
        }
        settings
            .groups
            .retain(|group| group.destinations.len() >= 2);
        if settings.active_route_id.as_deref() == Some(id.as_str()) {
            let devices = service.backend().list_devices()?;
            let next = settings
                .routes
                .iter()
                .find(|route| !route_unavailable(route, &devices))
                .map(|route| route.id.clone());
            settings.active_route_id = next.clone();
            if let Some(next) = next {
                apply_route_id(service, settings, profiles, &next)?;
            }
        }
        Ok(())
    })
    .await
}

#[tauri::command]
pub async fn outputs_set_ab_pair(
    app: AppHandle,
    profiles: State<'_, ProfileStore>,
    ids: Vec<String>,
) -> Result<OutputsState, CommandError> {
    output_command(app, profiles, move |_, settings, _| {
        let mut unique = Vec::new();
        for id in ids {
            if !unique.contains(&id) {
                unique.push(id);
            }
        }
        if unique.len() != 2 {
            return Err(CommandError::new(
                "outputs.ab_pair_size",
                "Select exactly two routes.",
            ));
        }
        for id in &unique {
            if route_with_id(&settings.routes, id).is_none() {
                return Err(CommandError::new(
                    "outputs.route_not_found",
                    "That route no longer exists.",
                ));
            }
        }
        settings.ab_pair = unique;
        Ok(())
    })
    .await
}

#[tauri::command]
pub async fn outputs_switch_ab(
    app: AppHandle,
    profiles: State<'_, ProfileStore>,
) -> Result<OutputsState, CommandError> {
    let state = output_command(app.clone(), profiles, move |service, settings, profiles| {
        if settings.ab_pair.len() != 2 {
            return Err(CommandError::new(
                "outputs.ab_pair_size",
                "Select exactly two routes.",
            ));
        }
        let [first, second] = [settings.ab_pair[0].clone(), settings.ab_pair[1].clone()];
        let target = if settings.active_route_id.as_deref() == Some(first.as_str()) {
            second
        } else {
            first
        };
        apply_route_id(service, settings, profiles, &target)
    })
    .await?;
    crate::output_fallback::user_chose(&app);
    Ok(state)
}

#[tauri::command]
pub async fn outputs_set_group_destination_muted(
    app: AppHandle,
    profiles: State<'_, ProfileStore>,
    group_id: String,
    route_id: String,
    muted: bool,
) -> Result<OutputsState, CommandError> {
    output_command(app, profiles, move |_, settings, _| {
        let group = settings
            .groups
            .iter_mut()
            .find(|group| group.id == group_id)
            .ok_or_else(|| {
                CommandError::new("outputs.group_not_found", "That group no longer exists.")
            })?;
        let destination = group
            .destinations
            .iter_mut()
            .find(|destination| destination.route_id == route_id)
            .ok_or_else(|| {
                CommandError::new(
                    "outputs.destination_not_found",
                    "That destination was removed.",
                )
            })?;
        destination.muted = muted;
        Ok(())
    })
    .await
}

#[tauri::command]
pub async fn outputs_set_group_destination_trim(
    app: AppHandle,
    profiles: State<'_, ProfileStore>,
    group_id: String,
    route_id: String,
    trim_db: f64,
) -> Result<OutputsState, CommandError> {
    output_command(app, profiles, move |_, settings, _| {
        let group = settings
            .groups
            .iter_mut()
            .find(|group| group.id == group_id)
            .ok_or_else(|| {
                CommandError::new("outputs.group_not_found", "That group no longer exists.")
            })?;
        let destination = group
            .destinations
            .iter_mut()
            .find(|destination| destination.route_id == route_id)
            .ok_or_else(|| {
                CommandError::new(
                    "outputs.destination_not_found",
                    "That destination was removed.",
                )
            })?;
        destination.trim_db = group_trim(trim_db);
        Ok(())
    })
    .await
}

#[tauri::command]
pub async fn outputs_set_group_playing(
    app: AppHandle,
    profiles: State<'_, ProfileStore>,
    group_id: String,
    playing: bool,
) -> Result<OutputsState, CommandError> {
    let engine_app = app.clone();
    output_command(app, profiles, move |service, settings, _| {
        let group = settings
            .groups
            .iter_mut()
            .find(|group| group.id == group_id)
            .ok_or_else(|| {
                CommandError::new("outputs.group_not_found", "That group no longer exists.")
            })?;
        group.notice = None;
        let running = running_group_id().as_deref() == Some(group_id.as_str());
        if !playing {
            if running {
                stop_group_engine(&engine_app);
            }
            return Ok(());
        }
        if running {
            return Ok(());
        }
        let devices = service.backend().list_devices()?;
        let targets = group_targets(settings, &devices, &group_id)?;
        start_group_engine(&engine_app, &group_id, targets)
    })
    .await
}

#[tauri::command]
pub async fn outputs_create_group(
    app: AppHandle,
    profiles: State<'_, ProfileStore>,
    name: String,
    route_ids: Vec<String>,
) -> Result<OutputsState, CommandError> {
    output_command(app, profiles, move |service, settings, _| {
        if !cfg!(target_os = "macos") {
            return Err(CommandError::new(
                "outputs.groups_unsupported",
                "Multi-device output groups are macOS-only.",
            ));
        }
        let name = name.trim().to_string();
        if name.is_empty() {
            return Err(CommandError::new(
                "outputs.group_name_required",
                "Give the group a name.",
            ));
        }
        let mut unique = Vec::new();
        for id in route_ids {
            if !unique.contains(&id) {
                unique.push(id);
            }
        }
        if unique.len() < 2 {
            return Err(CommandError::new(
                "outputs.group_destinations",
                "Pick at least two routes.",
            ));
        }
        let devices = service.backend().list_devices()?;
        let mut rates = Vec::new();
        for id in &unique {
            let route = route_with_id(&settings.routes, id).ok_or_else(|| {
                CommandError::new("outputs.route_not_found", "That route no longer exists.")
            })?;
            let device = output_device(&devices, &route.device_id).ok_or_else(|| {
                CommandError::new("outputs.device_missing", "A destination is disconnected.")
            })?;
            rates.push(device.nominal_sample_rate);
        }
        if let Some(error) = clock_mismatch(&rates) {
            return Err(error);
        }
        let id = unique_id(
            "group",
            &name,
            settings.groups.iter().map(|group| group.id.clone()),
        );
        settings.groups.push(StoredGroup {
            id,
            name,
            sample_rate: rates[0],
            destinations: unique
                .into_iter()
                .map(|route_id| StoredDestination {
                    route_id,
                    muted: false,
                    trim_db: 0.0,
                    extra: BTreeMap::new(),
                })
                .collect(),
            playing: false,
            notice: None,
            extra: BTreeMap::new(),
        });
        Ok(())
    })
    .await
}

#[tauri::command]
pub async fn outputs_delete_group(
    app: AppHandle,
    profiles: State<'_, ProfileStore>,
    id: String,
) -> Result<OutputsState, CommandError> {
    output_command(app, profiles, move |service, settings, _| {
        if !settings.groups.iter().any(|group| group.id == id) {
            return Err(CommandError::new(
                "outputs.group_not_found",
                "That group no longer exists.",
            ));
        }
        settings.groups.retain(|group| group.id != id);
        let devices = service.backend().list_devices()?;
        if let Some(fallback) = settings
            .routes
            .iter()
            .find(|route| !route_unavailable(route, &devices))
            .map(|route| route.id.clone())
        {
            settings.active_route_id = Some(fallback);
        }
        Ok(())
    })
    .await
}

// ---------------------------------------------------------------------------
// Group playback (experimental)
// ---------------------------------------------------------------------------

/// Destination trims only attenuate: -24..=0 dB in 0.1 dB steps.
fn group_trim(trim_db: f64) -> f64 {
    (trim_db.clamp(-24.0, 0.0) * 10.0).round() / 10.0
}

fn clock_mismatch(rates: &[f64]) -> Option<CommandError> {
    let first = *rates.first()?;
    rates
        .iter()
        .find(|rate| (*rate - first).abs() >= 0.5)
        .map(|other| {
            CommandError::new(
                "outputs.group_clock_mismatch",
                format!(
                    "Devices disagree on sample rate: {:.1} kHz and {:.1} kHz.",
                    first / 1000.0,
                    other / 1000.0
                ),
            )
        })
}

/// One group destination resolved to its device and channel pair.
#[derive(Clone, Debug, PartialEq)]
struct GroupTarget {
    route_id: String,
    device_uid: String,
    left_channel: u32,
    right_channel: u32,
    sample_rate: f64,
    trim_db: f64,
    muted: bool,
}

/// What the engine can play of a saved group right now. Destinations whose
/// route or device is unavailable are left out, each with the reason; channel
/// overlaps and clock mismatches among the rest refuse the whole group.
fn resolve_group(
    settings: &DeviceSettings,
    devices: &[AudioDevice],
    group_id: &str,
) -> Result<(Vec<GroupTarget>, Vec<CommandError>), CommandError> {
    let group = settings
        .groups
        .iter()
        .find(|group| group.id == group_id)
        .ok_or_else(|| {
            CommandError::new("outputs.group_not_found", "That group no longer exists.")
        })?;
    let mut targets: Vec<GroupTarget> = Vec::new();
    let mut unavailable = Vec::new();
    for destination in &group.destinations {
        let Some(route) = route_with_id(&settings.routes, &destination.route_id) else {
            unavailable.push(CommandError::new(
                "outputs.route_not_found",
                "A destination route no longer exists.",
            ));
            continue;
        };
        let Some(device) =
            output_device(devices, &route.device_id).filter(|_| !route_unavailable(route, devices))
        else {
            unavailable.push(CommandError::new(
                "outputs.group_device_missing",
                format!(
                    "{} is unavailable: its device is disconnected or lacks those channels.",
                    route.name
                ),
            ));
            continue;
        };
        let pair = [route.left_channel, route.right_channel];
        if targets.iter().any(|target| {
            target.device_uid == device.uid
                && (pair.contains(&target.left_channel) || pair.contains(&target.right_channel))
        }) {
            return Err(CommandError::new(
                "outputs.group_channels_overlap",
                format!(
                    "Two destinations share output channels on {}. Give each its own pair.",
                    device.name
                ),
            ));
        }
        targets.push(GroupTarget {
            route_id: route.id.clone(),
            device_uid: device.uid.clone(),
            left_channel: route.left_channel,
            right_channel: route.right_channel,
            sample_rate: device.nominal_sample_rate,
            trim_db: group_trim(destination.trim_db),
            muted: destination.muted,
        });
    }
    let rates: Vec<f64> = targets.iter().map(|target| target.sample_rate).collect();
    if let Some(error) = clock_mismatch(&rates) {
        return Err(error);
    }
    Ok((targets, unavailable))
}

/// Resolve a group for Play. Refuses, with the message the UI shows, anything
/// the engine would refuse, and any destination that cannot play.
fn group_targets(
    settings: &DeviceSettings,
    devices: &[AudioDevice],
    group_id: &str,
) -> Result<Vec<GroupTarget>, CommandError> {
    let (targets, unavailable) = resolve_group(settings, devices, group_id)?;
    if let Some(error) = unavailable.into_iter().next() {
        return Err(error);
    }
    if targets.len() < 2 {
        return Err(CommandError::new(
            "outputs.group_destinations",
            "Pick at least two routes.",
        ));
    }
    Ok(targets)
}

/// What a running group needs after its devices or settings changed.
#[derive(Debug, PartialEq)]
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
enum GroupChange {
    /// Nothing the engine depends on changed.
    Keep,
    /// Rebuild the aggregate for `targets`. `notice` names the destinations
    /// left out because they cannot play; `None` once every one is back.
    Rebuild {
        targets: Vec<GroupTarget>,
        notice: Option<String>,
    },
    /// Nothing can play; stop and say why.
    Stop(String),
}

/// Follow the saved group: drop destinations that went away and keep the
/// rest playing, take them back when they return, pick up rewired routes,
/// and rebuild when the engine saw its buffers change. Trim and mute never
/// rebuild; they apply live.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
fn group_change(
    settings: &DeviceSettings,
    devices: &[AudioDevice],
    group_id: &str,
    running: &[GroupTarget],
    faulted: bool,
) -> GroupChange {
    let (targets, unavailable) = match resolve_group(settings, devices, group_id) {
        Ok(resolved) => resolved,
        Err(error) => return GroupChange::Stop(format!("{} The group stopped.", error.message)),
    };
    if targets.is_empty() {
        let reason = unavailable
            .first()
            .map_or("No destination can play.", |error| error.message.as_str());
        return GroupChange::Stop(format!("{reason} The group stopped."));
    }
    let wiring = |targets: &[GroupTarget]| {
        targets
            .iter()
            .map(|target| {
                (
                    target.route_id.clone(),
                    target.device_uid.clone(),
                    target.left_channel,
                    target.right_channel,
                    target.sample_rate,
                )
            })
            .collect::<Vec<_>>()
    };
    if !faulted && wiring(&targets) == wiring(running) {
        return GroupChange::Keep;
    }
    let notice = (!unavailable.is_empty()).then(|| {
        let reasons: Vec<&str> = unavailable
            .iter()
            .map(|error| error.message.as_str())
            .collect();
        format!("{} Playing on the remaining outputs.", reasons.join(" "))
    });
    GroupChange::Rebuild { targets, notice }
}

#[cfg(target_os = "macos")]
struct GroupPlayback {
    group_id: String,
    session: nf_audio_macos::GroupSession,
    targets: Vec<GroupTarget>,
    /// System audio ran on the single output before the group took over.
    resume_live: bool,
}

/// The one running group. Replaced only with the settings lock held.
#[cfg(target_os = "macos")]
static GROUP_PLAYBACK: Mutex<Option<GroupPlayback>> = Mutex::new(None);

#[cfg(target_os = "macos")]
fn group_playback() -> std::sync::MutexGuard<'static, Option<GroupPlayback>> {
    GROUP_PLAYBACK
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

pub(crate) fn running_group_id() -> Option<String> {
    #[cfg(target_os = "macos")]
    {
        group_playback()
            .as_ref()
            .map(|playback| playback.group_id.clone())
    }
    #[cfg(not(target_os = "macos"))]
    {
        None
    }
}

/// Take over the engine and play `targets` as one processed mix. A running
/// group or single-output session is stopped first and, if the group cannot
/// start, system audio is restored as it was.
#[cfg(target_os = "macos")]
fn start_group_engine(
    app: &AppHandle,
    group_id: &str,
    targets: Vec<GroupTarget>,
) -> Result<(), CommandError> {
    use nf_audio_macos::{GroupDestination, GroupSession};
    // Every target shares this rate; `resolve_group` refused a mismatch.
    let sample_rate = targets.first().map_or(0.0, |target| target.sample_rate);
    let state = app.state::<AppState>();
    let mut resume_live = take_group_engine(app).unwrap_or(false);
    let live_running = state
        .live
        .lock()
        .map_err(|_| CommandError::internal("live audio lock poisoned"))?
        .is_some();
    if live_running {
        crate::stop_audio(app.clone(), app.state())?;
        resume_live = true;
    }
    let fail = |error: CommandError| {
        if resume_live {
            restore_live(app);
        }
        error
    };
    let tone = crate::current_settings(&state).map_err(fail)?;
    let runtime = state
        .correction
        .lock()
        .map_err(|_| fail(CommandError::internal("correction state lock poisoned")))
        .and_then(|mut control| {
            control.set_tone(tone);
            // A group mixes to several devices, so its level is the software volume.
            control.set_hardware_controls(false, false);
            control
                .prepare_session(sample_rate.round() as u32)
                .map_err(|message| fail(CommandError::internal(message)))
        })?;
    let destinations = targets
        .iter()
        .map(|target| GroupDestination {
            device_uid: target.device_uid.clone(),
            left_channel: target.left_channel,
            right_channel: target.right_channel,
            trim_db: target.trim_db,
            muted: target.muted,
        })
        .collect();
    match GroupSession::start(destinations, Box::new(crate::LiveEqProcessor::new(runtime))) {
        Ok(session) => {
            if let Ok(mut control) = state.correction.lock() {
                control.refresh_after_start();
            }
            *group_playback() = Some(GroupPlayback {
                group_id: group_id.to_string(),
                session,
                targets,
                resume_live,
            });
            // Every window and the phone now see the group's software path.
            crate::volume_control::emit_current(app, None);
            Ok(())
        }
        Err(error) => {
            if let Ok(mut control) = state.correction.lock() {
                control.clear_session();
            }
            Err(fail(group_start_error(&error)))
        }
    }
}

#[cfg(not(target_os = "macos"))]
fn start_group_engine(
    _app: &AppHandle,
    _group_id: &str,
    _targets: Vec<GroupTarget>,
) -> Result<(), CommandError> {
    Err(CommandError::new(
        "outputs.groups_unsupported",
        "Multi-device output groups are macOS-only.",
    ))
}

#[cfg(target_os = "macos")]
fn group_start_error(error: &nf_audio_macos::GroupError) -> CommandError {
    use nf_audio_macos::GroupError;
    let code = match error {
        GroupError::RateMismatch { .. } | GroupError::TapRate { .. } => {
            "outputs.group_clock_mismatch"
        }
        GroupError::DeviceMissing(_) | GroupError::DeviceDisconnected(_) => {
            "outputs.group_device_missing"
        }
        GroupError::ChannelsInvalid { .. }
        | GroupError::ChannelsOverlap { .. }
        | GroupError::UnsupportedLayout(_) => "outputs.group_layout_unsupported",
        _ => "outputs.group_start_failed",
    };
    CommandError::new(
        code,
        format!("The group could not start: {error}. No device settings were changed."),
    )
}

/// Stop the running group, if any, and release its correction session.
/// Returns whether system audio should be restored.
#[cfg(target_os = "macos")]
fn take_group_engine(app: &AppHandle) -> Option<bool> {
    let playback = group_playback().take()?;
    playback.session.stop();
    if let Ok(mut control) = app.state::<AppState>().correction.lock() {
        control.clear_session();
    }
    Some(playback.resume_live)
}

/// Stop the running group and hand back to system audio if it took over.
fn stop_group_engine(app: &AppHandle) {
    #[cfg(target_os = "macos")]
    {
        if take_group_engine(app) == Some(true) {
            restore_live(app);
        }
        // The default output's own controls apply again.
        crate::volume_control::emit_current(app, None);
    }
    #[cfg(not(target_os = "macos"))]
    let _ = app;
}

/// Quit: stop a playing group so system audio returns before the process ends.
pub(crate) fn stop_group_on_exit(app: &AppHandle) {
    #[cfg(target_os = "macos")]
    let _ = take_group_engine(app);
    #[cfg(not(target_os = "macos"))]
    let _ = app;
}

#[cfg(target_os = "macos")]
fn restore_live(app: &AppHandle) {
    if let Err(error) = tauri::async_runtime::block_on(crate::start_audio(app.clone(), app.state()))
    {
        tracing::error!(
            "group playback: could not restore system audio: {}",
            error.message
        );
    }
}

/// Keep saved `playing` flags truthful and apply trims live. A playing group
/// follows [`group_change`]: a destination that went away is dropped while the
/// rest keep playing, and the group stops (handing back to system audio) only
/// when nothing can play. The card shows why.
fn reconcile_group_playback(
    app: &AppHandle,
    service: &DeviceService,
    settings: &mut DeviceSettings,
) {
    #[cfg(target_os = "macos")]
    {
        let change = group_playback().as_ref().and_then(|playback| {
            // Unreadable devices say nothing about loss; keep playing.
            let devices = service.backend().list_devices().ok()?;
            let change = group_change(
                settings,
                &devices,
                &playback.group_id,
                &playback.targets,
                playback.session.faulted(),
            );
            Some((playback.group_id.clone(), change))
        });
        let notice = match change {
            None | Some((_, GroupChange::Keep)) => None,
            Some((group_id, GroupChange::Rebuild { targets, notice })) => {
                // A failed rebuild has already restored system audio.
                let notice = start_group_engine(app, &group_id, targets)
                    .map(|()| notice)
                    .unwrap_or_else(|error| Some(format!("{} The group stopped.", error.message)));
                Some((group_id, notice))
            }
            Some((group_id, GroupChange::Stop(reason))) => {
                stop_group_engine(app);
                Some((group_id, Some(reason)))
            }
        };
        if let Some((group_id, notice)) = notice {
            if let Some(group) = settings
                .groups
                .iter_mut()
                .find(|group| group.id == group_id)
            {
                group.notice = notice;
            }
        }
        // A group whose correction panicked keeps playing uncorrected; say so on its card.
        if let Some(playback) = group_playback()
            .as_ref()
            .filter(|playback| playback.session.panicked())
        {
            if let Some(group) = settings
                .groups
                .iter_mut()
                .find(|group| group.id == playback.group_id)
            {
                group.notice = Some(crate::CORRECTION_FAULT_NOTICE.to_string());
            }
        }
        if let Some(playback) = group_playback().as_ref() {
            let group = settings
                .groups
                .iter()
                .find(|group| group.id == playback.group_id);
            for (index, target) in playback.targets.iter().enumerate() {
                if let Some(destination) = group.and_then(|group| {
                    group
                        .destinations
                        .iter()
                        .find(|destination| destination.route_id == target.route_id)
                }) {
                    playback
                        .session
                        .set_destination(index, destination.trim_db, destination.muted);
                }
            }
        }
    }
    #[cfg(not(target_os = "macos"))]
    let _ = (app, service);
    let running = running_group_id();
    for group in &mut settings.groups {
        group.playing = running.as_deref() == Some(group.id.as_str());
    }
}

/// A destination can vanish while the Outputs page is closed; the device
/// watcher reconciles its group too, not only the next Outputs refresh.
fn reconcile_after_device_change(app: &AppHandle) {
    if running_group_id().is_none() {
        return;
    }
    let Ok(path) = device_settings_path(app) else {
        return;
    };
    let _guard = settings_guard();
    let Ok(mut settings) = DeviceSettings::load(&path) else {
        return;
    };
    reconcile_group_playback(app, service(), &mut settings);
    if let Err(error) = settings.save(&path) {
        tracing::error!("group playback: could not save group state: {error}");
    }
}

/// Software volume state for the master knob. `active` is true while the live
/// tap or a group runs: the level reaches the output only then.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SoftwareVolumeState {
    level: f32,
    active: bool,
}

fn software_volume_state(state: &AppState) -> Result<SoftwareVolumeState, CommandError> {
    let level = state
        .correction
        .lock()
        .map_err(|_| CommandError::internal("correction state lock poisoned"))?
        .software_volume();
    Ok(SoftwareVolumeState {
        level,
        active: crate::live_tap_running(state) || running_group_id().is_some(),
    })
}

/// Load the saved software volume into the live stage at launch. An unreadable
/// settings file leaves unity, the same as a fresh install.
pub(crate) fn restore_software_volume(app: &AppHandle, state: &AppState) {
    let Ok(path) = device_settings_path(app) else {
        return;
    };
    let Ok(settings) = DeviceSettings::load(&path) else {
        return;
    };
    if let Ok(control) = state.correction.lock() {
        let _ = control.set_software_volume(settings.software_volume);
    }
}

#[tauri::command]
pub fn software_volume_get(
    state: State<'_, AppState>,
) -> Result<SoftwareVolumeState, CommandError> {
    software_volume_state(&state)
}

/// Set the software volume used when the output has no hardware volume.
/// The level applies to the live tap at once and is saved for the next launch.
#[tauri::command]
pub async fn software_volume_set(
    app: AppHandle,
    state: State<'_, AppState>,
    level: f32,
) -> Result<SoftwareVolumeState, CommandError> {
    state
        .correction
        .lock()
        .map_err(|_| CommandError::internal("correction state lock poisoned"))?
        .set_software_volume(level)
        .map_err(|message| CommandError::new("software_volume.invalid", message))?;
    let worker_app = app.clone();
    tauri::async_runtime::spawn_blocking(move || {
        save_software_volume(&worker_app, level)?;
        crate::volume_control::emit_current(&worker_app, None);
        Ok::<(), CommandError>(())
    })
    .await
    .map_err(|error| CommandError::internal(format!("device worker failed: {error}")))??;
    software_volume_state(&state)
}

/// Save the software volume for the next launch. Blocking.
pub(crate) fn save_software_volume(app: &AppHandle, level: f32) -> Result<(), CommandError> {
    let path = device_settings_path(app)?;
    let _guard = settings_guard();
    let mut settings = DeviceSettings::load(&path)?;
    settings.software_volume = level;
    settings.save(&path)?;
    Ok(())
}

/// The build the volume-key Accessibility prompt was last shown for. This is
/// state, so it stays in the app data folder. Unreadable state gives `None`.
pub(crate) fn media_keys_prompted_build(app: &AppHandle) -> Option<String> {
    device_settings_path(app)
        .ok()
        .and_then(|path| DeviceSettings::load(&path).ok())
        .and_then(|settings| settings.media_keys_prompted_build)
}

pub(crate) fn save_media_keys_prompted_build(
    app: &AppHandle,
    prompted_build: Option<String>,
) -> Result<(), CommandError> {
    let path = device_settings_path(app)?;
    let _guard = settings_guard();
    let mut settings = DeviceSettings::load(&path)?;
    settings.media_keys_prompted_build = prompted_build;
    settings.save(&path)?;
    Ok(())
}

/// The login item value Neutrafi last applied. Unreadable state gives `None`.
pub(crate) fn launch_at_login_applied(app: &AppHandle) -> Option<bool> {
    device_settings_path(app)
        .ok()
        .and_then(|path| DeviceSettings::load(&path).ok())
        .and_then(|settings| settings.launch_at_login_applied)
}

pub(crate) fn save_launch_at_login_applied(
    app: &AppHandle,
    applied: bool,
) -> Result<(), CommandError> {
    let path = device_settings_path(app)?;
    let _guard = settings_guard();
    let mut settings = DeviceSettings::load(&path)?;
    settings.launch_at_login_applied = Some(applied);
    settings.save(&path)?;
    Ok(())
}

/// Set the device's own master volume.
///
/// Drags can produce dozens of input events per second. The command validates
/// the write once, then hands the latest level to the coalescer so CoreAudio
/// sees at most one write per 30 ms with the final value always written. The
/// UI keeps its own optimistic value until the device change event refreshes
/// it, so the returned state may still show the previous level.
#[tauri::command]
pub async fn outputs_set_device_volume(
    app: AppHandle,
    profiles: State<'_, ProfileStore>,
    device_id: String,
    percent: f32,
) -> Result<OutputsState, CommandError> {
    let event_app = app.clone();
    output_command(app, profiles, move |service, _, _| {
        if !percent.is_finite() || !(0.0..=100.0).contains(&percent) {
            return Err(CommandError::new(
                "outputs.volume_invalid",
                "Volume must be between 0 and 100 percent.",
            ));
        }
        match service.backend().get_volume(&device_id)? {
            Some(volume) if volume.writable => {}
            Some(_) => {
                return Err(CommandError::new(
                    "devices.unsupported",
                    format!("`{device_id}` reports its volume read-only."),
                ));
            }
            None => {
                return Err(CommandError::new(
                    "devices.unsupported",
                    format!("`{device_id}` exposes no volume control."),
                ));
            }
        }
        volume_coalescer().submit(device_id.clone(), percent / 100.0);
        // The coalescer has not written yet, so report the requested level.
        crate::volume_control::emit_current(&event_app, Some((&device_id, percent / 100.0)));
        Ok(())
    })
    .await
}

#[tauri::command]
pub async fn outputs_set_device_mute(
    app: AppHandle,
    profiles: State<'_, ProfileStore>,
    device_id: String,
    muted: bool,
) -> Result<OutputsState, CommandError> {
    let event_app = app.clone();
    output_command(app, profiles, move |service, _, _| {
        service.backend().set_mute(&device_id, muted)?;
        if !muted {
            crate::output_fallback::note_user_unmute(&device_id);
        }
        crate::volume_control::emit_current(&event_app, None);
        Ok(())
    })
    .await
}

/// Start one CoreAudio listener and forward every change as `device://changed`.
///
/// The frontend only uses the event as a refresh trigger; the payload is the
/// minimal kind so no device identifiers cross the event bus.
#[tauri::command]
pub fn devices_watch_start(app: AppHandle) -> Result<(), CommandError> {
    if WATCHER.get().is_some() {
        return Ok(());
    }
    let monitor = match service().backend().monitor() {
        Ok(monitor) => monitor,
        Err(error) if error.is_unsupported() => return Ok(()),
        Err(error) => return Err(error.into()),
    };
    let _ = WATCHER.set(());
    crate::output_fallback::initialize(service());
    let event_app = app.clone();
    let reconcile_app = app.clone();
    let window_app = app.clone();
    std::thread::spawn(move || {
        crate::output_fallback::watch_loop(
            &monitor.receiver,
            move || crate::output_fallback::stable_window(&window_app),
            move |latest| {
                reconcile_after_device_change(&event_app);
                if let Err(error) = event_app.emit(DEVICE_EVENT, latest) {
                    tracing::warn!("device event emit failed: {error}");
                }
                // Connected phones follow output list and default changes.
                crate::remote_commands::publish_state();
            },
            move || crate::output_fallback::reconcile_stable(&reconcile_app),
            crate::output_fallback::survey_running,
            || false,
        );
    });
    Ok(())
}

// ---------------------------------------------------------------------------
// App state and commands
// ---------------------------------------------------------------------------

fn sort_app_rows(rows: &mut [UiAppLevel]) {
    rows.sort_by(|left, right| {
        left.name
            .to_lowercase()
            .cmp(&right.name.to_lowercase())
            .then_with(|| {
                left.identifier
                    .to_lowercase()
                    .cmp(&right.identifier.to_lowercase())
            })
    });
    for (index, row) in rows.iter_mut().enumerate() {
        row.color = app_color(index).to_string();
    }
}

fn app_initial(name: &str) -> String {
    name.chars()
        .next()
        .map(|character| character.to_uppercase().collect::<String>())
        .unwrap_or_else(|| "?".to_string())
}

fn build_apps_state(
    service: &DeviceService,
    settings: &AppsSettings,
    apps_config: &crate::config::AppsConfig,
) -> Result<AppsState, CommandError> {
    let backend = service.backend();
    let mut capability = backend.process_capability();
    let processes: Vec<AudioProcess> = if capability.list_processes {
        match backend.list_audio_processes() {
            Ok(processes) => processes,
            Err(error) if error.is_unsupported() => {
                capability = ProcessAudioCapability::unsupported(error.to_string());
                Vec::new()
            }
            Err(error) => return Err(error.into()),
        }
    } else {
        Vec::new()
    };

    let mut running = Vec::new();
    let mut running_entries: BTreeMap<String, AudioProcess> = BTreeMap::new();
    let mut seen = HashSet::new();
    for process in processes
        .iter()
        .filter(|process| process.running_output && !process.bundle_id.is_empty())
    {
        let key = process.bundle_id.to_lowercase();
        if !seen.insert(key.clone()) {
            continue;
        }
        running_entries.insert(key, process.clone());
        let name = if process.name.is_empty() {
            process.bundle_id.clone()
        } else {
            process.name.clone()
        };
        running.push(UiRunningApp {
            initial: app_initial(&name),
            color: app_color(running.len()).to_string(),
            name,
            identifier: process.bundle_id.clone(),
        });
    }
    running.sort_by(|left, right| {
        left.name
            .to_lowercase()
            .cmp(&right.name.to_lowercase())
            .then_with(|| left.identifier.cmp(&right.identifier))
    });

    let exclusions: HashSet<String> = apps_config
        .excluded_apps
        .iter()
        .map(|entry| entry.identifier.to_lowercase())
        .collect();

    // Resolve the saved bundle IDs against the live process objects. This is
    // the same resolution the live tap uses, so the per-app status the UI
    // shows matches what the tap actually excludes.
    let exclusion_resolution = nf_devices::resolve_exclusions(
        &apps_config
            .excluded_apps
            .iter()
            .map(|entry| entry.identifier.clone())
            .collect::<Vec<_>>(),
        &processes,
    );
    let exclusions_supported = capability.exclusions;
    let taps_degraded =
        backend.app_mixer().is_none() && capability.per_app_volume && live_app_taps_degraded();
    let max_level = capability.max_level;

    let saved: BTreeMap<String, &StoredAppLevel> = settings
        .apps
        .iter()
        .map(|entry| (entry.identifier.to_lowercase(), entry))
        .collect();
    let pinned: BTreeMap<String, &crate::config::ExcludedApp> = apps_config
        .pinned_apps
        .iter()
        .map(|entry| (entry.identifier.to_lowercase(), entry))
        .collect();
    let hidden: BTreeMap<String, &crate::config::ExcludedApp> = apps_config
        .hidden_apps
        .iter()
        .map(|entry| (entry.identifier.to_lowercase(), entry))
        .collect();

    let make_row = |key: &str,
                    saved: Option<&StoredAppLevel>,
                    pinned_entry: Option<&crate::config::ExcludedApp>,
                    hidden_entry: Option<&crate::config::ExcludedApp>,
                    process: Option<&AudioProcess>,
                    pinned: bool|
     -> UiAppLevel {
        let name = [
            saved.map(|entry| entry.name.trim()),
            pinned_entry.map(|entry| entry.name.trim()),
            hidden_entry.map(|entry| entry.name.trim()),
            process.map(|process| process.name.trim()),
        ]
        .into_iter()
        .flatten()
        .find(|name| !name.is_empty())
        .map(str::to_string)
        .unwrap_or_else(|| name_from_identifier(key));
        let identifier = saved
            .map(|entry| entry.identifier.clone())
            .or_else(|| pinned_entry.map(|entry| entry.identifier.clone()))
            .or_else(|| hidden_entry.map(|entry| entry.identifier.clone()))
            .or_else(|| process.map(|process| process.bundle_id.clone()))
            .unwrap_or_else(|| key.to_string());
        let saved_level = saved.map(|entry| entry.level).unwrap_or(100).min(max_level);
        let saved_muted = saved.is_some_and(|entry| entry.muted);
        let (level, muted) = if backend.app_mixer().is_some() {
            match process {
                Some(process) => (
                    process.level.unwrap_or(saved_level).min(max_level),
                    process.muted.unwrap_or(saved_muted),
                ),
                None => (saved_level, saved_muted),
            }
        } else {
            (saved_level, saved_muted)
        };
        let excluded = exclusions_supported && exclusions.contains(&key.to_lowercase());
        let playing = process.is_some();
        UiAppLevel {
            id: identifier.clone(),
            name: name.clone(),
            identifier,
            initial: app_initial(&name),
            color: String::new(),
            level,
            muted,
            status: app_level_status(excluded, playing, taps_degraded).to_string(),
            activity: 0,
            playing,
            pinned,
            changed: saved.is_some(),
        }
    };

    let mut identifier_keys: BTreeMap<String, ()> = BTreeMap::new();
    for key in saved
        .keys()
        .chain(pinned.keys())
        .chain(running_entries.keys())
    {
        if !hidden.contains_key(key) {
            identifier_keys.insert(key.clone(), ());
        }
    }
    let mut apps: Vec<UiAppLevel> = identifier_keys
        .keys()
        .map(|key| {
            make_row(
                key,
                saved.get(key).copied(),
                pinned.get(key).copied(),
                None,
                running_entries.get(key),
                pinned.contains_key(key),
            )
        })
        .collect();
    sort_app_rows(&mut apps);

    let mut hidden_apps: Vec<UiAppLevel> = hidden
        .keys()
        .map(|key| {
            make_row(
                key,
                saved.get(key).copied(),
                None,
                hidden.get(key).copied(),
                running_entries.get(key),
                false,
            )
        })
        .collect();
    sort_app_rows(&mut hidden_apps);

    let capabilities = AppsCapabilities {
        per_app_volume: capability.per_app_volume,
        per_app_mute: capability.per_app_mute,
        list_processes: capability.list_processes,
        exclusions: exclusions_supported,
        // The live tap really omits the resolved process objects when the
        // platform supports it. Per-app status above says which saved apps are
        // currently matched; a saved app that is not running is excluded the
        // next time the watcher sees it.
        exclusions_applied: exclusions_supported,
        ducking: capability.ducking,
        activity_meter: activity_supported(),
        system_mixer: capability.system_mixer,
        max_level,
        detail: capability.detail.clone(),
    };

    Ok(AppsState {
        platform: service.platform().as_str(),
        permission: "granted",
        processing_enabled: true,
        ducking_enabled: apps_config.ducking,
        duck_level: u32::from(apps_config.duck_level.min(100)),
        apps,
        hidden_apps,
        exclusions: apps_config
            .excluded_apps
            .iter()
            .map(|entry| UiExclusion {
                id: entry.identifier.clone(),
                name: entry.name.clone(),
                identifier: entry.identifier.clone(),
                status: exclusion_resolution
                    .state(&entry.identifier, exclusions_supported)
                    .as_str()
                    .to_string(),
            })
            .collect(),
        running_apps: running,
        capabilities,
    })
}

/// Row status for one saved app. A playing app whose tap the HAL rejected is
/// "no-tap": it still plays, through the main mix, without its level.
fn app_level_status(excluded: bool, active: bool, taps_degraded: bool) -> &'static str {
    match (excluded, active) {
        (true, _) => "excluded",
        (false, true) if taps_degraded => "no-tap",
        (false, true) => "active",
        (false, false) => "waiting",
    }
}

fn live_app_taps_degraded() -> bool {
    #[cfg(target_os = "macos")]
    {
        nf_audio_macos::app_taps_degraded()
    }
    #[cfg(not(target_os = "macos"))]
    {
        false
    }
}

/// The live engine's view of the saved levels and ducking settings. App
/// gains may boost up to 2.0; the duck gain is capped at unity by the engine.
#[cfg(target_os = "macos")]
fn live_app_controls(
    settings: &AppsSettings,
    apps_config: &crate::config::AppsConfig,
) -> nf_audio_macos::AppControls {
    nf_audio_macos::AppControls {
        levels: settings
            .apps
            .iter()
            .map(|app| nf_audio_macos::AppLevel {
                bundle_id: app.identifier.clone(),
                gain: app.level.min(200) as f32 / 100.0,
                muted: app.muted,
            })
            .collect(),
        ducking: apps_config.ducking,
        duck_level: apps_config.duck_level.min(100) as f32 / 100.0,
        talk_apps: apps_config.talk_apps.clone(),
    }
}

/// Hand exclusions, per-app levels and ducking to the live engine. Exclusion
/// wins over a level: the engine never taps an excluded app.
fn sync_live_apps(settings: &AppsSettings, apps_config: &crate::config::AppsConfig) {
    #[cfg(target_os = "macos")]
    {
        nf_audio_macos::set_excluded_bundles(
            apps_config
                .excluded_apps
                .iter()
                .map(|entry| entry.identifier.clone()),
        );
        nf_audio_macos::set_app_controls(live_app_controls(settings, apps_config));
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = (settings, apps_config);
    }
}

pub(crate) fn emit_apps_changed(app: &AppHandle) {
    let _ = app.emit(APPS_EVENT, ());
}

/// Apply the config's App preferences to the live engine after an outside edit.
pub(crate) fn apply_apps_config(app: &AppHandle, apps_config: &crate::config::AppsConfig) {
    let Ok(path) = apps_settings_path(app) else {
        return;
    };
    let _guard = settings_guard();
    let settings = AppsSettings::load(&path).unwrap_or_default();
    sync_live_apps(&settings, apps_config);
    emit_apps_changed(app);
}

fn apply_app_change<F>(
    path: &Path,
    service: &DeviceService,
    apps_config: &crate::config::AppsConfig,
    change: F,
) -> Result<AppsState, CommandError>
where
    F: FnOnce(
        &DeviceService,
        &mut AppsSettings,
        &crate::config::AppsConfig,
    ) -> Result<(), CommandError>,
{
    let original = AppsSettings::load(path)?;
    let mut settings = original.clone();
    change(service, &mut settings, apps_config)?;
    let changed = settings != original;
    if changed {
        if service.backend().app_mixer().is_none() {
            sync_live_apps(&settings, apps_config);
        }
        let state = build_apps_state(service, &settings, apps_config)?;
        settings.save(path)?;
        return Ok(state);
    }
    build_apps_state(service, &settings, apps_config)
}

async fn app_command<F>(app: AppHandle, change: F) -> Result<AppsState, CommandError>
where
    F: FnOnce(
            &DeviceService,
            &mut AppsSettings,
            &crate::config::AppsConfig,
        ) -> Result<(), CommandError>
        + Send
        + 'static,
{
    let path = apps_settings_path(&app)?;
    let config = crate::config::manager(&app);
    tauri::async_runtime::spawn_blocking(move || {
        let _guard = settings_guard();
        let apps_config = config.config().apps;
        apply_app_change(&path, service(), &apps_config, change)
    })
    .await
    .map_err(|error| CommandError::internal(format!("apps worker failed: {error}")))?
}

pub(crate) async fn apps_state_for(app: AppHandle) -> Result<AppsState, CommandError> {
    app_command(app, |_, _, _| Ok(())).await
}

async fn apps_config_command<F>(app: AppHandle, change: F) -> Result<AppsState, CommandError>
where
    F: FnOnce(
            &DeviceService,
            &mut AppsSettings,
            &mut crate::config::AppsConfig,
        ) -> Result<(), CommandError>
        + Send
        + 'static,
{
    let path = apps_settings_path(&app)?;
    let manager = crate::config::manager(&app);
    let (state, snapshot) = tauri::async_runtime::spawn_blocking(move || {
        let _guard = settings_guard();
        let mut settings = AppsSettings::load(&path)?;
        let mut apps_config = manager.config().apps;
        change(service(), &mut settings, &mut apps_config)?;
        let snapshot = manager.set_section("apps", &apps_config)?;
        if service().backend().app_mixer().is_none() {
            sync_live_apps(&settings, &snapshot.config.apps);
        }
        let state = build_apps_state(service(), &settings, &snapshot.config.apps)?;
        Ok::<_, CommandError>((state, snapshot))
    })
    .await
    .map_err(|error| CommandError::internal(format!("apps worker failed: {error}")))??;
    crate::config::publish_apps(&app, &snapshot);
    Ok(state)
}

#[tauri::command]
pub async fn apps_state(app: AppHandle) -> Result<AppsState, CommandError> {
    apps_state_for(app).await
}

/// Load the saved exclusions, levels and ducking and hand them to the live
/// engine without building the whole Apps page state. The shell calls this
/// once at launch so a session started before the Apps page is opened still
/// excludes DAWs and applies per-app levels.
#[tauri::command]
pub async fn apps_sync_exclusions(app: AppHandle) -> Result<(), CommandError> {
    let path = apps_settings_path(&app)?;
    let config = crate::config::manager(&app);
    tauri::async_runtime::spawn_blocking(move || {
        let _guard = settings_guard();
        let settings = AppsSettings::load(&path)?;
        sync_live_apps(&settings, &config.config().apps);
        Ok(())
    })
    .await
    .map_err(|error| CommandError::internal(format!("apps worker failed: {error}")))?
}

/// Live per-app activity, polled by the open Apps page. macOS reports only
/// apps that already have their own tap: tapping more apps for a meter would
/// rebuild the live session and interrupt the sound.
#[tauri::command]
pub async fn apps_activity() -> Result<Vec<AppActivity>, CommandError> {
    tauri::async_runtime::spawn_blocking(|| {
        #[cfg(target_os = "macos")]
        {
            Ok(nf_audio_macos::take_app_peaks()
                .into_iter()
                .map(|(identifier, peak)| AppActivity {
                    identifier: identifier.to_lowercase(),
                    activity: activity_percent(peak),
                })
                .collect())
        }
        #[cfg(target_os = "windows")]
        {
            service()
                .backend()
                .app_mixer()
                .map_or_else(|| Ok(Vec::new()), |mixer| mixer.app_activity())
                .map(|rows| {
                    rows.into_iter()
                        .map(|(identifier, activity)| AppActivity {
                            identifier: identifier.to_lowercase(),
                            activity: activity.min(100),
                        })
                        .collect()
                })
                .map_err(CommandError::from)
        }
        #[cfg(not(any(target_os = "macos", target_os = "windows")))]
        {
            Ok(Vec::new())
        }
    })
    .await
    .map_err(|error| CommandError::internal(format!("apps worker failed: {error}")))?
}

fn validate_identifier(value: &str) -> Result<String, CommandError> {
    crate::config::validate_app_identifier(value).map_err(|error| {
        CommandError::new(
            "apps.invalid_identifier",
            format!("Use an app identifier: {error}."),
        )
    })?;
    Ok(value.to_string())
}

fn name_from_identifier(identifier: &str) -> String {
    let stem = identifier
        .trim_end_matches(".exe")
        .trim_end_matches(".desktop");
    let last = stem.split('.').rfind(|part| !part.is_empty());
    last.map(|part| {
        let mut characters = part.chars();
        match characters.next() {
            Some(first) => format!("{}{}", first.to_uppercase(), characters.as_str()),
            None => identifier.to_string(),
        }
    })
    .unwrap_or_else(|| identifier.to_string())
}

fn require_per_app_volume(service: &DeviceService) -> Result<(), CommandError> {
    let capability = service.backend().process_capability();
    if capability.per_app_volume {
        return Ok(());
    }
    Err(CommandError::new(
        "apps.per_app_unsupported",
        capability
            .detail
            .clone()
            .unwrap_or_else(|| "Per-app gain is not available in this build.".to_string()),
    ))
}

fn require_per_app_mute(service: &DeviceService) -> Result<(), CommandError> {
    let capability = service.backend().process_capability();
    if capability.per_app_mute {
        return Ok(());
    }
    Err(CommandError::new(
        "apps.per_app_unsupported",
        capability
            .detail
            .clone()
            .unwrap_or_else(|| "Per-app mute is not available in this build.".to_string()),
    ))
}

fn running_process(service: &DeviceService, identifier: &str) -> Option<AudioProcess> {
    service
        .backend()
        .list_audio_processes()
        .ok()?
        .into_iter()
        .find(|process| {
            process.running_output && process.bundle_id.eq_ignore_ascii_case(identifier)
        })
}

fn resolve_app_name(
    service: &DeviceService,
    settings: &AppsSettings,
    apps_config: &crate::config::AppsConfig,
    identifier: &str,
) -> String {
    let saved = settings.apps.iter().find(|entry| {
        entry.identifier.eq_ignore_ascii_case(identifier) && !entry.name.trim().is_empty()
    });
    let named = |entries: &[crate::config::ExcludedApp]| {
        entries
            .iter()
            .find(|entry| entry.identifier.eq_ignore_ascii_case(identifier))
            .map(|entry| entry.name.clone())
    };
    if let Some(entry) = saved {
        return entry.name.clone();
    }
    if let Some(name) = named(&apps_config.pinned_apps) {
        return name;
    }
    if let Some(name) = named(&apps_config.hidden_apps) {
        return name;
    }
    if let Some(process) = service
        .backend()
        .list_audio_processes()
        .ok()
        .and_then(|processes| {
            processes
                .into_iter()
                .find(|process| process.bundle_id.eq_ignore_ascii_case(identifier))
        })
    {
        let name = if process.name.trim().is_empty() {
            process.bundle_id
        } else {
            process.name
        };
        if !name.trim().is_empty() {
            return name;
        }
    }
    name_from_identifier(identifier)
}

fn resolve_app_identifier(
    service: &DeviceService,
    settings: &AppsSettings,
    apps_config: &crate::config::AppsConfig,
    target: &str,
) -> Result<String, CommandError> {
    let state = build_apps_state(service, settings, apps_config)?;
    let items: Vec<(String, String)> = state
        .apps
        .iter()
        .map(|app| (app.identifier.clone(), app.name.clone()))
        .collect();
    match crate::name_match::resolve_name(target, &items) {
        Ok(id) => Ok(id),
        Err(crate::name_match::MatchError::NotFound { .. }) => state
            .hidden_apps
            .iter()
            .find(|app| app.identifier.eq_ignore_ascii_case(target))
            .map(|app| app.identifier.clone())
            .ok_or_else(|| {
                crate::name_match::MatchError::NotFound {
                    target: target.to_string(),
                }
                .into_command_error()
            }),
        Err(error) => Err(error.into_command_error()),
    }
}

fn set_app_level(
    service: &DeviceService,
    settings: &mut AppsSettings,
    apps_config: &crate::config::AppsConfig,
    identifier: &str,
    level: f32,
) -> Result<(), CommandError> {
    require_per_app_volume(service)?;
    let capability = service.backend().process_capability();
    let percent = level.round().clamp(0.0, capability.max_level as f32) as u32;
    if let Some(mixer) = service.backend().app_mixer() {
        mixer.set_app_level(identifier, percent)?;
    }
    let process = running_process(service, identifier);
    let name = resolve_app_name(service, settings, apps_config, identifier);
    if let Some(entry) = settings
        .apps
        .iter_mut()
        .find(|entry| entry.identifier.eq_ignore_ascii_case(identifier))
    {
        entry.level = percent;
        return Ok(());
    }
    settings.apps.push(StoredAppLevel {
        identifier: identifier.to_string(),
        name,
        level: percent,
        muted: process.and_then(|process| process.muted).unwrap_or(false),
        extra: BTreeMap::new(),
    });
    Ok(())
}

fn set_app_muted(
    service: &DeviceService,
    settings: &mut AppsSettings,
    apps_config: &crate::config::AppsConfig,
    identifier: &str,
    muted: bool,
) -> Result<(), CommandError> {
    require_per_app_mute(service)?;
    let capability = service.backend().process_capability();
    if let Some(mixer) = service.backend().app_mixer() {
        mixer.set_app_mute(identifier, muted)?;
    }
    let process = running_process(service, identifier);
    let name = resolve_app_name(service, settings, apps_config, identifier);
    if let Some(entry) = settings
        .apps
        .iter_mut()
        .find(|entry| entry.identifier.eq_ignore_ascii_case(identifier))
    {
        entry.muted = muted;
        return Ok(());
    }
    settings.apps.push(StoredAppLevel {
        identifier: identifier.to_string(),
        name,
        level: process
            .and_then(|process| process.level)
            .unwrap_or(100)
            .min(capability.max_level),
        muted,
        extra: BTreeMap::new(),
    });
    Ok(())
}

pub(crate) async fn set_app_level_target(
    app: AppHandle,
    target: String,
    level: f32,
) -> Result<AppsState, CommandError> {
    let event_app = app.clone();
    let state = app_command(app, move |service, settings, apps_config| {
        require_per_app_volume(service)?;
        let identifier = resolve_app_identifier(service, settings, apps_config, &target)?;
        set_app_level(service, settings, apps_config, &identifier, level)
    })
    .await?;
    emit_apps_changed(&event_app);
    Ok(state)
}

pub(crate) async fn set_app_muted_target(
    app: AppHandle,
    target: String,
    muted: Option<bool>,
) -> Result<AppsState, CommandError> {
    let event_app = app.clone();
    let state = app_command(app, move |service, settings, apps_config| {
        require_per_app_mute(service)?;
        let identifier = resolve_app_identifier(service, settings, apps_config, &target)?;
        let current = running_process(service, &identifier)
            .and_then(|process| process.muted)
            .or_else(|| {
                settings
                    .apps
                    .iter()
                    .find(|entry| entry.identifier.eq_ignore_ascii_case(&identifier))
                    .map(|entry| entry.muted)
            })
            .unwrap_or(false);
        set_app_muted(
            service,
            settings,
            apps_config,
            &identifier,
            muted.unwrap_or(!current),
        )
    })
    .await?;
    emit_apps_changed(&event_app);
    Ok(state)
}

fn require_ducking(service: &DeviceService) -> Result<(), CommandError> {
    let capability = service.backend().process_capability();
    if capability.ducking {
        return Ok(());
    }
    Err(CommandError::new(
        "apps.ducking_unsupported",
        capability
            .detail
            .unwrap_or_else(|| "Auto-ducking needs a private tap per app.".to_string()),
    ))
}

#[tauri::command]
pub async fn apps_set_level(
    app: AppHandle,
    identifier: String,
    level: f32,
) -> Result<AppsState, CommandError> {
    app_command(app, move |service, settings, apps_config| {
        set_app_level(service, settings, apps_config, &identifier, level)
    })
    .await
}

#[tauri::command]
pub async fn apps_set_muted(
    app: AppHandle,
    identifier: String,
    muted: bool,
) -> Result<AppsState, CommandError> {
    app_command(app, move |service, settings, apps_config| {
        set_app_muted(service, settings, apps_config, &identifier, muted)
    })
    .await
}

#[tauri::command]
pub async fn apps_set_ducking(app: AppHandle, enabled: bool) -> Result<AppsState, CommandError> {
    apps_config_command(app, move |service, _, apps| {
        require_ducking(service)?;
        apps.ducking = enabled;
        Ok(())
    })
    .await
}

#[tauri::command]
pub async fn apps_set_duck_level(app: AppHandle, level: f32) -> Result<AppsState, CommandError> {
    apps_config_command(app, move |service, _, apps| {
        require_ducking(service)?;
        apps.duck_level = level.round().clamp(0.0, 100.0) as u8;
        Ok(())
    })
    .await
}

fn pin_app(apps: &mut crate::config::AppsConfig, identifier: &str, name: String) {
    apps.hidden_apps
        .retain(|entry| !entry.identifier.eq_ignore_ascii_case(identifier));
    if let Some(entry) = apps
        .pinned_apps
        .iter_mut()
        .find(|entry| entry.identifier.eq_ignore_ascii_case(identifier))
    {
        entry.name = name;
    } else {
        apps.pinned_apps.push(crate::config::ExcludedApp {
            name,
            identifier: identifier.to_string(),
        });
    }
}

fn add_app(
    service: &DeviceService,
    settings: &AppsSettings,
    apps: &mut crate::config::AppsConfig,
    identifier: &str,
    name: Option<String>,
) -> Result<(), CommandError> {
    let identifier = validate_identifier(identifier)?;
    if apps
        .pinned_apps
        .iter()
        .any(|entry| entry.identifier.eq_ignore_ascii_case(&identifier))
    {
        return Err(CommandError::new("apps.duplicate", "Already added."));
    }
    let name = name
        .filter(|value| !value.trim().is_empty())
        .unwrap_or_else(|| resolve_app_name(service, settings, apps, &identifier));
    pin_app(apps, &identifier, name);
    Ok(())
}

#[tauri::command]
pub async fn apps_add(
    app: AppHandle,
    identifier: String,
    name: Option<String>,
) -> Result<AppsState, CommandError> {
    apps_config_command(app, move |service, settings, apps| {
        add_app(service, settings, apps, &identifier, name)
    })
    .await
}

#[tauri::command]
pub async fn apps_pin(
    app: AppHandle,
    identifier: String,
    name: Option<String>,
) -> Result<AppsState, CommandError> {
    apps_config_command(app, move |service, settings, apps| {
        let identifier = validate_identifier(&identifier)?;
        let name = name
            .filter(|value| !value.trim().is_empty())
            .unwrap_or_else(|| resolve_app_name(service, settings, apps, &identifier));
        pin_app(apps, &identifier, name);
        Ok(())
    })
    .await
}

#[tauri::command]
pub async fn apps_unpin(app: AppHandle, identifier: String) -> Result<AppsState, CommandError> {
    apps_config_command(app, move |_, _, apps| {
        apps.pinned_apps
            .retain(|entry| !entry.identifier.eq_ignore_ascii_case(&identifier));
        Ok(())
    })
    .await
}

#[tauri::command]
pub async fn apps_hide(
    app: AppHandle,
    identifier: String,
    name: Option<String>,
) -> Result<AppsState, CommandError> {
    apps_config_command(app, move |service, settings, apps| {
        let identifier = validate_identifier(&identifier)?;
        let name = name
            .filter(|value| !value.trim().is_empty())
            .unwrap_or_else(|| resolve_app_name(service, settings, apps, &identifier));
        apps.pinned_apps
            .retain(|entry| !entry.identifier.eq_ignore_ascii_case(&identifier));
        if let Some(entry) = apps
            .hidden_apps
            .iter_mut()
            .find(|entry| entry.identifier.eq_ignore_ascii_case(&identifier))
        {
            entry.name = name;
        } else {
            apps.hidden_apps
                .push(crate::config::ExcludedApp { name, identifier });
        }
        Ok(())
    })
    .await
}

#[tauri::command]
pub async fn apps_unhide(app: AppHandle, identifier: String) -> Result<AppsState, CommandError> {
    apps_config_command(app, move |_, _, apps| {
        apps.hidden_apps
            .retain(|entry| !entry.identifier.eq_ignore_ascii_case(&identifier));
        Ok(())
    })
    .await
}

#[tauri::command]
pub async fn apps_remove(app: AppHandle, identifier: String) -> Result<AppsState, CommandError> {
    app_command(app, move |_, settings, _| {
        settings
            .apps
            .retain(|entry| !entry.identifier.eq_ignore_ascii_case(&identifier));
        Ok(())
    })
    .await
}

#[tauri::command]
pub async fn apps_add_exclusion(
    app: AppHandle,
    identifier: String,
    name: Option<String>,
) -> Result<AppsState, CommandError> {
    apps_config_command(app, move |service, _, apps| {
        let capability = service.backend().process_capability();
        if !capability.exclusions {
            return Err(CommandError::new(
                "apps.exclusions_unsupported",
                capability.detail.clone().unwrap_or_else(|| {
                    if cfg!(target_os = "windows") {
                        "Arbitrary app exclusion is not possible on Windows A/B.".to_string()
                    } else if cfg!(target_os = "macos") {
                        "Excluding an app from the live tap needs macOS 14.4 or newer.".to_string()
                    } else {
                        "Linux app exclusions need PipeWire link management.".to_string()
                    }
                }),
            ));
        }
        let identifier = validate_identifier(&identifier)?;
        if apps
            .excluded_apps
            .iter()
            .any(|entry| entry.identifier.eq_ignore_ascii_case(&identifier))
        {
            return Ok(());
        }
        apps.excluded_apps.push(crate::config::ExcludedApp {
            name: name
                .filter(|value| !value.trim().is_empty())
                .unwrap_or_else(|| name_from_identifier(&identifier)),
            identifier,
        });
        Ok(())
    })
    .await
}

#[tauri::command]
pub async fn apps_remove_exclusion(app: AppHandle, id: String) -> Result<AppsState, CommandError> {
    apps_config_command(app, move |_, _, apps| {
        apps.excluded_apps.retain(|entry| entry.identifier != id);
        Ok(())
    })
    .await
}

// ---------------------------------------------------------------------------
// Tests
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;
    use crate::profile_store::ProfileStore;
    use nf_devices::{sample_output, sample_process, DeviceBackend, FakeBackend};
    use std::sync::atomic::{AtomicU64, Ordering};

    #[test]
    fn settings_without_software_volume_load_at_unity() {
        // A state.json written before the field existed must keep its routes.
        let settings: DeviceSettings =
            serde_json::from_str(r#"{"routes":[],"groups":[],"deviceProfiles":{},"activeRouteId":null,"abPair":[],"followSystemOutput":true,"fallback":"system","returnWhenReappears":false}"#)
                .expect("legacy settings");
        assert_eq!(settings.software_volume, 1.0);
    }

    struct TempDir {
        path: PathBuf,
    }

    impl TempDir {
        fn new() -> Self {
            static COUNTER: AtomicU64 = AtomicU64::new(0);
            let unique = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .expect("clock")
                .as_nanos();
            let sequence = COUNTER.fetch_add(1, Ordering::Relaxed);
            let path = std::env::temp_dir().join(format!(
                "nf-device-commands-{}-{unique}-{sequence}",
                std::process::id()
            ));
            fs::create_dir_all(&path).expect("temp dir");
            Self { path }
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.path);
        }
    }

    use nf_devices::sample_process_with_object;

    fn service_with(devices: Vec<AudioDevice>, processes: Vec<AudioProcess>) -> DeviceService {
        let backend = FakeBackend::with_devices(devices);
        backend.set_processes(processes);
        DeviceService::new(Box::new(backend))
    }

    fn service_with_capability(
        devices: Vec<AudioDevice>,
        processes: Vec<AudioProcess>,
        capability: ProcessAudioCapability,
    ) -> DeviceService {
        let backend = FakeBackend::with_devices(devices).with_process_capability(capability);
        backend.set_processes(processes);
        DeviceService::new(Box::new(backend))
    }

    fn profiles(temp: &TempDir) -> ProfileStore {
        let store = ProfileStore::new(temp.path.join("profiles"));
        store.ensure_seeded().expect("seed profiles");
        store
    }

    #[test]
    fn settings_round_trip_and_corrupt_files_stay_put() {
        let temp = TempDir::new();
        let path = temp.path.join("devices").join("state.json");
        let mut settings = DeviceSettings::default();
        settings.routes.push(StoredRoute {
            id: "route-main".to_string(),
            name: "Main".to_string(),
            device_id: "dev-a".to_string(),
            left_channel: 1,
            right_channel: 2,
            mode: "stereo".to_string(),
            trim_db: -1.5,
            balance: 0,
            extra: BTreeMap::new(),
        });
        settings
            .device_profiles
            .insert("dev-a".to_string(), Some("flat".to_string()));
        settings.save(&path).expect("save");
        let loaded = DeviceSettings::load(&path).expect("load");
        assert_eq!(loaded.routes.len(), 1);
        assert_eq!(
            loaded
                .device_profiles
                .get("dev-a")
                .cloned()
                .flatten()
                .as_deref(),
            Some("flat")
        );

        fs::write(&path, "not json").expect("corrupt");
        let fallback = DeviceSettings::load(&path).expect("corrupt is non-fatal");
        assert!(fallback.routes.is_empty());
        assert_eq!(fs::read_to_string(&path).unwrap(), "not json");
    }

    #[test]
    fn outputs_state_seeds_a_route_and_reports_capabilities() {
        let temp = TempDir::new();
        let profiles = profiles(&temp);
        let mut output = sample_output("dev-a", "Main Output");
        output.is_default_output = true;
        let service = service_with(vec![output], Vec::new());
        let mut settings = DeviceSettings::default();
        let state = build_outputs_state(
            &service,
            &mut settings,
            &profiles,
            &crate::config::OutputsConfig::default(),
        )
        .expect("state");
        assert_eq!(state.platform, nf_devices::Platform::current().as_str());
        assert_eq!(state.devices.len(), 1);
        assert_eq!(state.devices[0].id, "dev-a");
        assert_eq!(state.devices[0].volume, "hardware");
        assert!(state.devices[0].capabilities.volume);
        assert_eq!(
            state.devices[0].capabilities.sample_rate,
            cfg!(target_os = "macos")
        );
        assert_eq!(state.routes.len(), 1);
        assert_eq!(state.active_output_id.as_deref(), Some("dev-a"));
        assert_eq!(
            state.active_route_id.as_deref(),
            Some(state.routes[0].id.as_str())
        );
        assert!(state.capabilities.default_output);
        assert_eq!(state.capabilities.group_playback, cfg!(target_os = "macos"));
        assert!(state.profiles.iter().any(|profile| profile.id == "flat"));
    }

    #[test]
    fn applying_a_route_switches_output_and_activates_its_profile() {
        let temp = TempDir::new();
        let profiles = profiles(&temp);
        let service = service_with(
            vec![
                sample_output("dev-a", "Main Output"),
                sample_output("dev-b", "Nearfields"),
            ],
            Vec::new(),
        );
        let mut settings = DeviceSettings::default();
        settings.groups.push(StoredGroup {
            id: "group-a".to_string(),
            name: "Pair".to_string(),
            sample_rate: 48_000.0,
            destinations: vec![StoredDestination {
                route_id: "route-b".to_string(),
                muted: false,
                trim_db: 0.0,
                extra: BTreeMap::new(),
            }],
            playing: false,
            notice: None,
            extra: BTreeMap::new(),
        });
        build_outputs_state(
            &service,
            &mut settings,
            &profiles,
            &crate::config::OutputsConfig::default(),
        )
        .expect("state");
        settings
            .device_profiles
            .insert("dev-b".to_string(), Some("flat".to_string()));
        let route_b = settings
            .routes
            .iter()
            .find(|route| route.device_id == "dev-b")
            .expect("route b")
            .id
            .clone();
        apply_route_id(&service, &mut settings, &profiles, &route_b).expect("apply");
        assert_eq!(
            service.backend().default_output_uid().unwrap().as_deref(),
            Some("dev-b")
        );
        assert_eq!(profiles.list().unwrap().active_id.as_deref(), Some("flat"));
        assert_eq!(settings.active_route_id.as_deref(), Some(route_b.as_str()));
    }

    #[test]
    fn an_unplugged_device_marks_its_routes_unavailable() {
        let temp = TempDir::new();
        let profiles = profiles(&temp);
        let service = service_with(vec![sample_output("dev-a", "Main Output")], Vec::new());
        let mut settings = DeviceSettings::default();
        let outputs_config = crate::config::OutputsConfig::default();
        build_outputs_state(&service, &mut settings, &profiles, &outputs_config)
            .expect("seeded state");
        let missing = service_with(Vec::new(), Vec::new());
        let state = build_outputs_state(&missing, &mut settings, &profiles, &outputs_config)
            .expect("missing state");
        assert!(state.devices.is_empty());
        assert!(state.routes.iter().all(|route| route.unavailable));
        assert!(state.active_output_id.is_none());
    }

    #[test]
    fn apps_state_lists_running_processes_but_never_claims_gain() {
        let service = service_with(
            vec![sample_output("dev-a", "Main Output")],
            vec![
                sample_process("com.spotify.client", "Spotify", 10),
                sample_process("com.tidal.app", "TIDAL", 11),
            ],
        );
        let mut settings = AppsSettings::default();
        settings.apps.push(StoredAppLevel {
            identifier: "com.spotify.client".to_string(),
            name: "Spotify".to_string(),
            level: 55,
            muted: false,
            extra: BTreeMap::new(),
        });
        let mut apps_config = crate::config::AppsConfig::default();
        apps_config.excluded_apps.push(crate::config::ExcludedApp {
            name: "REAPER".to_string(),
            identifier: "com.cockos.reaper".to_string(),
        });
        settings.apps.push(StoredAppLevel {
            identifier: "com.cockos.reaper".to_string(),
            name: "REAPER".to_string(),
            level: 100,
            muted: false,
            extra: BTreeMap::new(),
        });
        let state = build_apps_state(&service, &settings, &apps_config).expect("apps state");
        assert_eq!(state.platform, nf_devices::Platform::current().as_str());
        assert_eq!(state.running_apps.len(), 2);
        assert_eq!(state.apps.len(), 3);
        // Rows sort by name: REAPER waiting, Spotify saved and playing, TIDAL playing only.
        assert_eq!(state.apps[0].name, "REAPER");
        assert_eq!(state.apps[0].status, "waiting");
        assert!(state.apps[0].changed && !state.apps[0].playing);
        assert_eq!(state.apps[1].name, "Spotify");
        assert_eq!(state.apps[1].status, "active");
        assert!(state.apps[1].playing && state.apps[1].changed);
        assert_eq!(state.apps[2].name, "TIDAL");
        assert!(state.apps[2].playing && !state.apps[2].changed);
        assert_eq!(state.exclusions.len(), 1);
        assert!(!state.capabilities.per_app_volume);
        assert!(!state.capabilities.per_app_mute);
        assert!(state.capabilities.list_processes);
        assert!(!state.capabilities.exclusions);
        assert!(!state.capabilities.exclusions_applied);
        assert_eq!(state.exclusions[0].status, "unsupported");
        assert!(!state.capabilities.ducking);
    }

    #[test]
    fn exclusion_status_separates_applied_from_not_running() {
        let service = service_with_capability(
            vec![sample_output("dev-a", "Main Output")],
            vec![sample_process_with_object(
                "com.ableton.live",
                "Ableton Live",
                12,
                201,
            )],
            ProcessAudioCapability::listing_with_exclusions("test backend"),
        );
        let settings = AppsSettings::default();
        let mut apps_config = crate::config::AppsConfig::default();
        for (name, identifier) in [
            ("Ableton Live", "com.ableton.live"),
            ("REAPER", "com.cockos.reaper"),
        ] {
            apps_config.excluded_apps.push(crate::config::ExcludedApp {
                name: name.to_string(),
                identifier: identifier.to_string(),
            });
        }

        let state = build_apps_state(&service, &settings, &apps_config).expect("apps state");
        assert!(state.capabilities.exclusions);
        assert!(state.capabilities.exclusions_applied);
        assert_eq!(state.exclusions.len(), 2);
        assert_eq!(state.exclusions[0].status, "applied");
        assert_eq!(state.exclusions[1].status, "not-running");

        let unsupported = service_with(vec![sample_output("dev-a", "Main Output")], Vec::new());
        let state = build_apps_state(&unsupported, &settings, &apps_config).expect("apps state");
        assert!(!state.capabilities.exclusions_applied);
        assert!(state
            .exclusions
            .iter()
            .all(|entry| entry.status == "unsupported"));
    }

    fn per_app_service(processes: Vec<AudioProcess>) -> DeviceService {
        service_with_capability(
            vec![sample_output("dev-a", "Main Output")],
            processes,
            ProcessAudioCapability::per_app("test taps"),
        )
    }

    fn spotify_level(level: u32) -> StoredAppLevel {
        StoredAppLevel {
            identifier: "com.spotify.client".to_string(),
            name: "Spotify".to_string(),
            level,
            muted: false,
            extra: BTreeMap::new(),
        }
    }

    #[test]
    fn apps_state_reports_per_app_control_when_the_backend_has_taps() {
        let service = per_app_service(vec![sample_process("com.spotify.client", "Spotify", 10)]);
        let mut settings = AppsSettings::default();
        settings.apps.push(spotify_level(55));
        let state = build_apps_state(&service, &settings, &crate::config::AppsConfig::default())
            .expect("apps state");
        assert!(state.capabilities.per_app_volume);
        assert!(state.capabilities.per_app_mute);
        assert!(state.capabilities.ducking);
        assert!(state.capabilities.exclusions);
        assert_eq!(state.apps[0].status, "active");
        assert_eq!(state.apps[0].level, 55);
    }

    #[test]
    fn rejected_app_taps_show_no_tap_for_playing_apps_only() {
        assert_eq!(app_level_status(false, true, true), "no-tap");
        assert_eq!(app_level_status(false, true, false), "active");
        assert_eq!(app_level_status(false, false, true), "waiting");
        assert_eq!(app_level_status(true, true, true), "excluded");
    }

    #[test]
    fn level_and_mute_commands_follow_the_backend_capability() {
        let mut settings = AppsSettings::default();
        settings.apps.push(spotify_level(100));
        let apps_config = crate::config::AppsConfig::default();

        let readonly = service_with(vec![sample_output("dev-a", "Main Output")], Vec::new());
        assert!(readonly.backend().app_mixer().is_none());
        let error = set_app_level(
            &readonly,
            &mut settings,
            &apps_config,
            "com.spotify.client",
            40.0,
        )
        .expect_err("listing-only backend");
        assert_eq!(error.code, "apps.per_app_unsupported");
        assert_eq!(error.message, "fake backend");
        let error = set_app_muted(
            &readonly,
            &mut settings,
            &apps_config,
            "com.spotify.client",
            true,
        )
        .expect_err("listing-only backend");
        assert_eq!(error.code, "apps.per_app_unsupported");
        assert_eq!(settings.apps[0].level, 100);
        assert!(!settings.apps[0].muted);

        let taps = per_app_service(vec![
            sample_process("com.spotify.client", "Spotify", 10),
            sample_process("com.tidal.app", "TIDAL", 11),
        ]);
        set_app_level(
            &taps,
            &mut settings,
            &apps_config,
            "COM.SPOTIFY.CLIENT",
            40.4,
        )
        .expect("level");
        assert_eq!(settings.apps[0].level, 40);
        set_app_level(
            &taps,
            &mut settings,
            &apps_config,
            "com.spotify.client",
            150.0,
        )
        .expect("boost");
        assert_eq!(settings.apps[0].level, 150);
        set_app_level(
            &taps,
            &mut settings,
            &apps_config,
            "com.spotify.client",
            260.0,
        )
        .expect("clamped boost");
        assert_eq!(settings.apps[0].level, 200);
        set_app_level(
            &taps,
            &mut settings,
            &apps_config,
            "com.spotify.client",
            -5.0,
        )
        .expect("level");
        assert_eq!(settings.apps[0].level, 0);
        set_app_muted(
            &taps,
            &mut settings,
            &apps_config,
            "com.spotify.client",
            true,
        )
        .expect("mute");
        assert!(settings.apps[0].muted);
        // Setting a playing app that was never saved keeps it listed as changed.
        set_app_level(&taps, &mut settings, &apps_config, "com.tidal.app", 55.0).expect("playing");
        let tidal = settings
            .apps
            .iter()
            .find(|entry| entry.identifier == "com.tidal.app")
            .expect("saved tidal level");
        assert_eq!(tidal.level, 55);
        assert_eq!(tidal.name, "TIDAL");
    }

    #[test]
    fn ducking_needs_the_ducking_capability() {
        let listing = service_with_capability(
            vec![sample_output("dev-a", "Main Output")],
            Vec::new(),
            ProcessAudioCapability::listing_with_exclusions("exclusions only"),
        );
        let error = require_ducking(&listing).expect_err("no per-app peaks");
        assert_eq!(error.code, "apps.ducking_unsupported");
        assert_eq!(error.message, "exclusions only");
        require_ducking(&per_app_service(Vec::new())).expect("taps duck");
    }

    #[test]
    fn apps_state_uses_ducking_from_config() {
        let service = per_app_service(Vec::new());
        let settings = AppsSettings::default();
        let apps_config = crate::config::AppsConfig {
            ducking: false,
            duck_level: 20,
            ..Default::default()
        };
        let state = build_apps_state(&service, &settings, &apps_config).expect("apps state");
        assert!(!state.ducking_enabled);
        assert_eq!(state.duck_level, 20);
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn live_controls_allow_boost_and_keep_ducking() {
        let mut settings = AppsSettings::default();
        let mut muted = spotify_level(55);
        muted.muted = true;
        settings.apps.push(muted);
        settings.apps.push(StoredAppLevel {
            identifier: "com.boost.app".to_string(),
            name: "Boost".to_string(),
            level: 155,
            muted: false,
            extra: BTreeMap::new(),
        });
        settings.apps.push(StoredAppLevel {
            identifier: "com.max.app".to_string(),
            name: "Max".to_string(),
            level: 250,
            muted: false,
            extra: BTreeMap::new(),
        });
        let apps_config = crate::config::AppsConfig {
            duck_level: 35,
            ..Default::default()
        };
        let controls = live_app_controls(&settings, &apps_config);
        assert_eq!(controls.levels.len(), 3);
        assert!((controls.levels[0].gain - 0.55).abs() < 1e-6);
        assert!(controls.levels[0].muted);
        assert!((controls.levels[1].gain - 1.55).abs() < 1e-6);
        assert!((controls.levels[2].gain - 2.0).abs() < 1e-6);
        assert!(controls.ducking);
        assert!((controls.duck_level - 0.35).abs() < 1e-6);
        assert_eq!(controls.talk_apps.len(), 4);
    }

    #[test]
    fn list_holds_playing_pinned_changed_and_omits_hidden() {
        let service = per_app_service(vec![
            sample_process("com.tidal.app", "Tidal", 11),
            sample_process("com.spotify.client", "Spotify", 10),
        ]);
        let mut settings = AppsSettings::default();
        settings.apps.push(spotify_level(40));
        settings.apps.push(StoredAppLevel {
            identifier: "com.hidden.app".to_string(),
            name: "Hidden Player".to_string(),
            level: 25,
            muted: true,
            extra: BTreeMap::new(),
        });
        let apps_config = crate::config::AppsConfig {
            pinned_apps: vec![
                crate::config::ExcludedApp {
                    name: "Pinned".to_string(),
                    identifier: "com.pinned.app".to_string(),
                },
                crate::config::ExcludedApp {
                    name: "Spotify".to_string(),
                    identifier: "com.spotify.client".to_string(),
                },
            ],
            hidden_apps: vec![crate::config::ExcludedApp {
                name: "Hidden Player".to_string(),
                identifier: "com.hidden.app".to_string(),
            }],
            ..Default::default()
        };

        let state = build_apps_state(&service, &settings, &apps_config).expect("apps state");
        let names: Vec<&str> = state.apps.iter().map(|app| app.name.as_str()).collect();
        assert_eq!(names, vec!["Pinned", "Spotify", "Tidal"]);

        let spotify = state
            .apps
            .iter()
            .find(|app| app.identifier == "com.spotify.client")
            .expect("spotify row");
        assert!(spotify.playing && spotify.pinned && spotify.changed);
        assert_eq!(spotify.level, 40);

        let tidal = state
            .apps
            .iter()
            .find(|app| app.identifier == "com.tidal.app")
            .expect("tidal row");
        assert!(tidal.playing && !tidal.pinned && !tidal.changed);
        assert_eq!(tidal.level, 100);

        let pinned = state
            .apps
            .iter()
            .find(|app| app.identifier == "com.pinned.app")
            .expect("pinned row");
        assert!(!pinned.playing && pinned.pinned && !pinned.changed);
        assert_eq!(pinned.status, "waiting");

        assert!(!state
            .apps
            .iter()
            .any(|app| app.identifier == "com.hidden.app"));
        let hidden = state
            .hidden_apps
            .iter()
            .find(|app| app.identifier == "com.hidden.app")
            .expect("hidden row");
        assert_eq!(hidden.name, "Hidden Player");
        assert_eq!(hidden.level, 25);
        assert!(hidden.muted && hidden.changed);
        assert_eq!(settings.apps.len(), 2);
    }

    #[test]
    fn system_mixer_uses_process_level_and_saves_changes() {
        let mut first = sample_process("com.spotify.client", "Spotify", 10);
        first.level = Some(55);
        first.muted = Some(true);
        let mut second = sample_process("com.spotify.client", "Spotify", 11);
        second.level = Some(20);
        second.muted = Some(false);
        let backend = FakeBackend::with_devices(vec![sample_output("dev-a", "Main Output")])
            .with_process_capability(ProcessAudioCapability::system_mixer(150, "mixer"));
        backend.set_processes(vec![first, second]);
        let service = DeviceService::new(Box::new(backend.clone()));
        let mut settings = AppsSettings::default();
        let pinned = StoredAppLevel {
            identifier: "com.pinned.app".to_string(),
            name: "Pinned".to_string(),
            level: 70,
            muted: true,
            extra: BTreeMap::new(),
        };
        settings.apps.push(pinned);
        let apps_config = crate::config::AppsConfig {
            pinned_apps: vec![crate::config::ExcludedApp {
                name: "Pinned".to_string(),
                identifier: "com.pinned.app".to_string(),
            }],
            ..Default::default()
        };

        let state = build_apps_state(&service, &settings, &apps_config).expect("apps state");
        assert!(state.capabilities.system_mixer);
        assert_eq!(state.capabilities.max_level, 150);
        let spotify = state
            .apps
            .iter()
            .find(|app| app.identifier == "com.spotify.client")
            .expect("spotify row");
        assert_eq!(spotify.level, 55, "first process wins");
        assert!(spotify.muted && spotify.playing && !spotify.changed);
        let pinned_row = state
            .apps
            .iter()
            .find(|app| app.identifier == "com.pinned.app")
            .expect("pinned row");
        assert_eq!(pinned_row.level, 70);
        assert!(pinned_row.muted && !pinned_row.playing && pinned_row.changed);

        set_app_level(
            &service,
            &mut settings,
            &apps_config,
            "com.spotify.client",
            180.0,
        )
        .expect("level");
        assert!(backend
            .list_audio_processes()
            .unwrap()
            .iter()
            .all(|process| process.level == Some(150)));
        let saved = settings
            .apps
            .iter()
            .find(|entry| entry.identifier == "com.spotify.client")
            .expect("saved spotify");
        assert_eq!(saved.level, 150);
        assert!(saved.muted);

        set_app_muted(
            &service,
            &mut settings,
            &apps_config,
            "com.spotify.client",
            false,
        )
        .expect("mute");
        assert!(backend
            .list_audio_processes()
            .unwrap()
            .iter()
            .all(|process| process.muted == Some(false)));
        let state = build_apps_state(&service, &settings, &apps_config).expect("apps state");
        let spotify = state
            .apps
            .iter()
            .find(|app| app.identifier == "com.spotify.client")
            .expect("spotify row");
        assert_eq!(spotify.level, 150);
        assert!(!spotify.muted && spotify.changed);
    }

    #[test]
    fn per_app_capability_advertises_boost_to_200_percent() {
        let capability = ProcessAudioCapability::per_app("taps");
        assert_eq!(capability.max_level, 200);
        let service = per_app_service(Vec::new());
        let mut settings = AppsSettings::default();
        let apps_config = crate::config::AppsConfig::default();
        set_app_level(
            &service,
            &mut settings,
            &apps_config,
            "com.spotify.client",
            150.0,
        )
        .expect("boost");
        assert_eq!(settings.apps[0].level, 150);
        let state = build_apps_state(&service, &settings, &apps_config).expect("apps state");
        assert_eq!(state.capabilities.max_level, 200);
        assert_eq!(state.apps[0].level, 150);
        settings.apps[0].level = 250;
        let state = build_apps_state(&service, &settings, &apps_config).expect("apps state");
        assert_eq!(state.apps[0].level, 200);
    }

    #[test]
    fn hidden_app_is_reachable_by_exact_identifier_only() {
        let service = per_app_service(Vec::new());
        let settings = AppsSettings::default();
        let apps_config = crate::config::AppsConfig {
            hidden_apps: vec![crate::config::ExcludedApp {
                name: "Hidden".to_string(),
                identifier: "com.hidden.app".to_string(),
            }],
            ..Default::default()
        };
        assert_eq!(
            resolve_app_identifier(&service, &settings, &apps_config, "com.hidden.app").unwrap(),
            "com.hidden.app"
        );
        assert!(resolve_app_identifier(&service, &settings, &apps_config, "Hidden").is_err());
    }

    #[test]
    fn identifier_validation_matches_the_ui_contract() {
        for valid in [
            "com.vendor.app".to_string(),
            "spotify.exe".to_string(),
            "firefox".to_string(),
            "Some App.exe".to_string(),
            "a".repeat(256),
        ] {
            assert_eq!(validate_identifier(&valid).unwrap(), valid);
        }
        for invalid in [
            String::new(),
            " leading".to_string(),
            "trailing ".to_string(),
            "bad\nid".to_string(),
            "a".repeat(257),
        ] {
            assert!(
                validate_identifier(&invalid).is_err(),
                "expected `{invalid}` to be rejected"
            );
        }
    }

    #[test]
    fn reading_apps_state_does_not_touch_the_settings_file() {
        let temp = TempDir::new();
        let path = temp.path.join("apps.json");
        let service = per_app_service(Vec::new());
        let apps_config = crate::config::AppsConfig::default();
        let settings = AppsSettings {
            apps: vec![spotify_level(55)],
        };
        settings.save(&path).expect("seed settings");
        let good = fs::read_to_string(&path).expect("read good");
        apply_app_change(&path, &service, &apps_config, |_, _, _| Ok(())).expect("read state");
        assert_eq!(fs::read_to_string(&path).unwrap(), good);

        fs::write(&path, "not { json").expect("corrupt settings");
        apply_app_change(&path, &service, &apps_config, |_, _, _| Ok(()))
            .expect("read corrupt state");
        assert_eq!(fs::read_to_string(&path).unwrap(), "not { json");
    }

    #[test]
    fn adding_a_playing_or_saved_app_pins_it_and_only_a_pinned_app_is_duplicate() {
        let service = per_app_service(vec![sample_process("com.spotify.client", "Spotify", 10)]);
        let mut settings = AppsSettings {
            apps: vec![spotify_level(55)],
        };
        let mut apps_config = crate::config::AppsConfig::default();
        add_app(
            &service,
            &settings,
            &mut apps_config,
            "com.spotify.client",
            None,
        )
        .expect("playing app can be pinned");
        assert_eq!(apps_config.pinned_apps.len(), 1);
        assert_eq!(apps_config.pinned_apps[0].name, "Spotify");
        let error = add_app(
            &service,
            &settings,
            &mut apps_config,
            "com.spotify.client",
            None,
        )
        .expect_err("already pinned");
        assert_eq!(error.code, "apps.duplicate");
        assert!(
            settings.apps.len() == 1,
            "adding does not write a saved level"
        );
        settings.apps.clear();
    }

    fn route(id: &str, device: &str, left: u32, right: u32) -> StoredRoute {
        StoredRoute {
            id: id.to_string(),
            name: id.to_string(),
            device_id: device.to_string(),
            left_channel: left,
            right_channel: right,
            mode: "stereo".to_string(),
            trim_db: 0.0,
            balance: 0,
            extra: BTreeMap::new(),
        }
    }

    fn group_settings(routes: Vec<StoredRoute>) -> DeviceSettings {
        let mut settings = DeviceSettings::default();
        settings.groups.push(StoredGroup {
            id: "group-a".to_string(),
            name: "Pair".to_string(),
            sample_rate: 48_000.0,
            destinations: routes
                .iter()
                .map(|route| StoredDestination {
                    route_id: route.id.clone(),
                    muted: route.id == "near",
                    trim_db: 3.0,
                    extra: BTreeMap::new(),
                })
                .collect(),
            playing: false,
            notice: None,
            extra: BTreeMap::new(),
        });
        settings.routes = routes;
        settings
    }

    fn interface(uid: &str, channels: u32) -> AudioDevice {
        let mut device = sample_output(uid, uid);
        device.output_channels = channels;
        device
    }

    #[test]
    fn group_targets_map_routes_to_device_channel_pairs() {
        let settings = group_settings(vec![
            route("main", "dev-a", 1, 2),
            route("near", "box", 4, 3),
        ]);
        let devices = vec![sample_output("dev-a", "Main"), interface("box", 4)];
        let targets = group_targets(&settings, &devices, "group-a").expect("targets");
        assert!(targets.iter().all(|target| target.sample_rate == 48_000.0));
        assert_eq!(
            targets
                .iter()
                .map(|target| (
                    target.device_uid.as_str(),
                    target.left_channel,
                    target.right_channel
                ))
                .collect::<Vec<_>>(),
            vec![("dev-a", 1, 2), ("box", 4, 3)]
        );
        // A saved boost is played at unity; mute is carried through.
        assert_eq!(targets[0].trim_db, 0.0);
        assert!(targets[1].muted);
    }

    #[test]
    fn group_targets_refuse_what_the_engine_would() {
        let code = |settings: &DeviceSettings, devices: &[AudioDevice], id: &str| {
            group_targets(settings, devices, id).unwrap_err().code
        };
        let pair = group_settings(vec![
            route("main", "dev-a", 1, 2),
            route("near", "dev-b", 1, 2),
        ]);
        let both = vec![sample_output("dev-a", "A"), sample_output("dev-b", "B")];
        assert_eq!(code(&pair, &both, "missing"), "outputs.group_not_found");
        assert_eq!(
            code(&pair, &both[..1], "group-a"),
            "outputs.group_device_missing"
        );

        let mut dead = both.clone();
        dead[1].alive = false;
        assert_eq!(
            code(&pair, &dead, "group-a"),
            "outputs.group_device_missing"
        );

        let mut slow = both.clone();
        slow[1].nominal_sample_rate = 44_100.0;
        let error = group_targets(&pair, &slow, "group-a").unwrap_err();
        assert_eq!(error.code, "outputs.group_clock_mismatch");
        assert!(error.message.contains("48.0 kHz and 44.1 kHz"));

        let overlap = group_settings(vec![route("main", "box", 1, 2), route("near", "box", 2, 3)]);
        assert_eq!(
            code(&overlap, &[interface("box", 4)], "group-a"),
            "outputs.group_channels_overlap"
        );

        let mut single = pair.clone();
        single.groups[0].destinations.truncate(1);
        assert_eq!(
            code(&single, &both, "group-a"),
            "outputs.group_destinations"
        );
    }

    fn rebuilt(change: GroupChange) -> (Vec<String>, Option<String>) {
        match change {
            GroupChange::Rebuild { targets, notice } => (
                targets.into_iter().map(|target| target.route_id).collect(),
                notice,
            ),
            other => panic!("expected a rebuild, got {other:?}"),
        }
    }

    #[test]
    fn a_playing_group_drops_a_lost_destination_and_keeps_the_rest() {
        let settings = group_settings(vec![
            route("main", "dev-a", 1, 2),
            route("near", "box", 3, 4),
        ]);
        let devices = vec![sample_output("dev-a", "A"), interface("box", 4)];
        let running = group_targets(&settings, &devices, "group-a").expect("targets");
        assert_eq!(
            group_change(&settings, &devices, "group-a", &running, false),
            GroupChange::Keep
        );

        // Unplug the box: keep playing on the main pair and say why.
        let (routes, notice) = rebuilt(group_change(
            &settings,
            &devices[..1],
            "group-a",
            &running,
            false,
        ));
        assert_eq!(routes, vec!["main"]);
        let notice = notice.expect("notice names the lost destination");
        assert!(notice.contains("near is unavailable"), "{notice}");
        assert!(notice.ends_with("Playing on the remaining outputs."));

        // Plug it back: rebuild with both and clear the notice.
        let degraded = group_targets(&settings, &devices[..1], "group-a").unwrap_err();
        assert_eq!(degraded.code, "outputs.group_device_missing");
        let (main_only, _) = resolve_group(&settings, &devices[..1], "group-a").expect("main");
        assert_eq!(
            rebuilt(group_change(
                &settings, &devices, "group-a", &main_only, false
            )),
            (vec!["main".to_string(), "near".to_string()], None)
        );

        // Nothing left: stop with the reason.
        match group_change(&settings, &[], "group-a", &running, false) {
            GroupChange::Stop(reason) => {
                assert!(reason.contains("main is unavailable"), "{reason}");
                assert!(reason.ends_with("The group stopped."));
            }
            other => panic!("expected a stop, got {other:?}"),
        }
        assert!(matches!(
            group_change(&settings, &devices, "deleted", &running, false),
            GroupChange::Stop(_)
        ));
    }

    #[test]
    fn a_playing_group_rebuilds_for_rewiring_and_faults_but_not_for_trims() {
        let settings = group_settings(vec![
            route("main", "dev-a", 1, 2),
            route("near", "box", 3, 4),
        ]);
        let devices = vec![sample_output("dev-a", "A"), interface("box", 4)];
        let running = group_targets(&settings, &devices, "group-a").expect("targets");

        let mut rewired = settings.clone();
        rewired.routes[1].left_channel = 1;
        rewired.routes[1].right_channel = 2;
        let (_, notice) = rebuilt(group_change(&rewired, &devices, "group-a", &running, false));
        assert_eq!(notice, None);

        let mut retimed = devices.clone();
        retimed[0].nominal_sample_rate = 44_100.0;
        retimed[1].nominal_sample_rate = 44_100.0;
        let (routes, _) = rebuilt(group_change(
            &settings, &retimed, "group-a", &running, false,
        ));
        assert_eq!(routes.len(), 2, "both devices moved to 44.1 kHz together");

        retimed[1].nominal_sample_rate = 48_000.0;
        assert!(matches!(
            group_change(&settings, &retimed, "group-a", &running, false),
            GroupChange::Stop(reason) if reason.contains("disagree on sample rate")
        ));

        let (routes, _) = rebuilt(group_change(&settings, &devices, "group-a", &running, true));
        assert_eq!(routes.len(), 2, "a buffer fault rebuilds the same group");

        let mut trimmed = settings.clone();
        trimmed.groups[0].destinations[0].trim_db = -12.0;
        trimmed.groups[0].destinations[1].muted = false;
        assert_eq!(
            group_change(&trimmed, &devices, "group-a", &running, false),
            GroupChange::Keep,
            "trim and mute apply live without a rebuild"
        );
    }

    #[test]
    fn group_trims_only_attenuate() {
        assert_eq!(group_trim(6.0), 0.0);
        assert_eq!(group_trim(-3.04), -3.0);
        assert_eq!(group_trim(-40.0), -24.0);
    }

    #[test]
    fn group_state_shows_trims_at_most_unity_and_the_notice() {
        let temp = TempDir::new();
        let profiles = profiles(&temp);
        let service = service_with(
            vec![sample_output("dev-a", "A"), sample_output("dev-b", "B")],
            Vec::new(),
        );
        let mut settings = group_settings(vec![
            route("main", "dev-a", 1, 2),
            route("near", "dev-b", 1, 2),
        ]);
        settings.groups[0].notice = Some("B went away.".to_string());
        let state = build_outputs_state(
            &service,
            &mut settings,
            &profiles,
            &crate::config::OutputsConfig::default(),
        )
        .expect("state");
        let group = &state.groups[0];
        assert!(group
            .destinations
            .iter()
            .all(|destination| destination.trim_db == 0.0));
        assert_eq!(group.notice.as_deref(), Some("B went away."));
        assert!(!group.playing);
    }

    #[test]
    fn neighbor_output_wraps_in_listed_order() {
        let outputs = vec![
            ("a".to_string(), "A".to_string()),
            ("b".to_string(), "B".to_string()),
            ("c".to_string(), "C".to_string()),
        ];
        assert_eq!(
            neighbor_output(&outputs, Some("a"), 1).as_deref(),
            Some("b")
        );
        assert_eq!(
            neighbor_output(&outputs, Some("c"), 1).as_deref(),
            Some("a")
        );
        assert_eq!(
            neighbor_output(&outputs, Some("a"), -1).as_deref(),
            Some("c")
        );
        assert_eq!(
            neighbor_output(&outputs, Some("b"), -1).as_deref(),
            Some("a")
        );
        assert_eq!(
            neighbor_output(&outputs, Some("missing"), 1).as_deref(),
            Some("a")
        );
        assert_eq!(
            neighbor_output(&outputs, Some("missing"), -1).as_deref(),
            Some("c")
        );
        assert_eq!(
            neighbor_output(&outputs[..1], Some("a"), 1).as_deref(),
            Some("a")
        );
        assert_eq!(neighbor_output(&[], None, 1), None);
    }
    #[test]
    fn activity_percent_clamps_peaks() {
        assert_eq!(activity_percent(0.0), 0);
        assert_eq!(activity_percent(-0.2), 0);
        assert_eq!(activity_percent(f32::NAN), 0);
        assert_eq!(activity_percent(0.72), 72);
        assert_eq!(activity_percent(2.0), 100);
    }
}
