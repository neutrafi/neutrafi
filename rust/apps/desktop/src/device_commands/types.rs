//! Wire types for the outputs and apps screens.

#[allow(clippy::wildcard_imports)]
use super::*;

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DeviceCapabilities {
    pub(super) volume: bool,
    pub(super) mute: bool,
    pub(super) sample_rate: bool,
    pub(super) default_output: bool,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UiDevice {
    pub(super) id: String,
    pub(super) name: String,
    pub(super) kind: String,
    pub(super) transport: String,
    pub(super) sample_rate: f64,
    pub(super) volume: String,
    pub(super) connected: bool,
    pub(super) channels: u32,
    pub(super) volume_level: Option<f32>,
    pub(super) volume_writable: bool,
    pub(super) mute_writable: bool,
    pub(super) muted: bool,
    pub(super) sample_rates: Vec<f64>,
    pub(super) sample_rate_reason: Option<String>,
    pub(super) default_output: bool,
    pub(super) capabilities: DeviceCapabilities,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UiRoute {
    pub(super) id: String,
    pub(super) name: String,
    pub(super) device_id: String,
    pub(super) left_channel: u32,
    pub(super) right_channel: u32,
    pub(super) mode: String,
    pub(super) trim_db: f64,
    pub(super) balance: i32,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub(super) unavailable: bool,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UiDestination {
    pub(super) route_id: String,
    pub(super) muted: bool,
    pub(super) trim_db: f64,
}

#[derive(Debug, Clone, Copy, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RateMismatch {
    pub(super) rates: [f64; 2],
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UiGroup {
    pub(super) id: String,
    pub(super) name: String,
    pub(super) sample_rate: f64,
    pub(super) destinations: Vec<UiDestination>,
    pub(super) playing: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(super) error: Option<RateMismatch>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(super) notice: Option<String>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct OutputCapabilities {
    pub(super) default_output: bool,
    pub(super) sample_rate_change: bool,
    pub(super) volume: bool,
    pub(super) mute: bool,
    pub(super) groups: bool,
    pub(super) group_playback: bool,
    pub(super) notifications: bool,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct OutputsState {
    pub(super) platform: &'static str,
    pub(super) devices: Vec<UiDevice>,
    pub(super) routes: Vec<UiRoute>,
    pub(super) groups: Vec<UiGroup>,
    pub(super) active_output_id: Option<String>,
    pub(super) active_route_id: Option<String>,
    pub(super) compare_pair: Vec<String>,
    pub(super) follow_system_output: bool,
    pub(super) fallback: String,
    pub(super) priority: Vec<crate::config::PriorityOutput>,
    pub(super) return_when_reappears: bool,
    pub(super) survey_active: bool,
    pub(super) capabilities: OutputCapabilities,
    /// For the live chain, by device uid. The windows do not need it.
    #[serde(skip)]
    pub(super) routes_in_use: BTreeMap<String, nf_live::Route>,
}

impl OutputsState {
    /// The active default output's id and name, when one is connected.
    pub(crate) fn active_output(&self) -> Option<(String, String)> {
        let id = self.active_output_id.as_deref()?;
        let device = self.devices.iter().find(|device| device.id == id)?;
        Some((device.id.clone(), device.name.clone()))
    }

    /// The id and name of the output whose sound plays: a running group, or
    /// the active output.
    pub(crate) fn playing_output(&self) -> Option<(String, String)> {
        match self.groups.iter().find(|group| group.playing) {
            Some(group) => Some((group.id.clone(), group.name.clone())),
            None => self.active_output(),
        }
    }

    /// A playing group, then the connected output devices in backend listing order.
    pub(crate) fn connected_outputs(&self) -> Vec<(String, String)> {
        let groups = self.groups.iter().filter(|group| group.playing);
        let devices = self
            .devices
            .iter()
            .filter(|device| device.kind == "output" && device.connected);
        groups
            .map(|group| (group.id.clone(), group.name.clone()))
            .chain(devices.map(|device| (device.id.clone(), device.name.clone())))
            .collect()
    }
}

// ---------------------------------------------------------------------------
// UI-facing app model
// ---------------------------------------------------------------------------

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UiAppLevel {
    pub(super) id: String,
    pub(super) name: String,
    pub(super) identifier: String,
    pub(super) initial: String,
    pub(super) color: String,
    pub(super) level: u32,
    pub(super) muted: bool,
    pub(super) status: String,
    pub(super) activity: u32,
    pub(super) playing: bool,
    pub(super) pinned: bool,
    pub(super) changed: bool,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UiExclusion {
    pub(super) id: String,
    pub(super) name: String,
    pub(super) identifier: String,
    /// `applied`, `not-running`, or `unsupported`.
    pub(super) status: String,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UiRunningApp {
    pub(super) name: String,
    pub(super) identifier: String,
    pub(super) initial: String,
    pub(super) color: String,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AppsCapabilities {
    pub(super) per_app_volume: bool,
    pub(super) per_app_mute: bool,
    pub(super) list_processes: bool,
    pub(super) exclusions: bool,
    pub(super) exclusions_applied: bool,
    pub(super) ducking: bool,
    pub(super) activity_meter: bool,
    pub(super) system_mixer: bool,
    pub(super) max_level: u32,
    pub(super) detail: Option<String>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AppsState {
    pub(super) platform: &'static str,
    pub(super) processing_enabled: bool,
    /// Bit-perfect when Neutrafi is off: app controls are paused.
    pub(super) stepped_aside: bool,
    pub(super) ducking_enabled: bool,
    pub(super) duck_level: u32,
    pub(super) apps: Vec<UiAppLevel>,
    pub(super) hidden_apps: Vec<UiAppLevel>,
    pub(super) exclusions: Vec<UiExclusion>,
    pub(super) running_apps: Vec<UiRunningApp>,
    pub(super) capabilities: AppsCapabilities,
}

impl AppsState {
    /// Listed app rows as `(identifier, name, level, muted, status)`.
    pub(crate) fn saved_apps(&self) -> Vec<(String, String, u32, bool, String)> {
        self.apps.iter().map(app_row).collect()
    }

    pub(crate) fn hidden_apps(&self) -> Vec<(String, String, u32, bool, String)> {
        self.hidden_apps.iter().map(app_row).collect()
    }

    /// Why app levels and mutes are saved but not heard now. `None` while they apply.
    pub(crate) fn levels_wait(&self) -> Option<String> {
        if !self.processing_enabled {
            Some("Neutrafi is off. Saved levels apply when you turn it on.".to_string())
        } else if !self.capabilities.per_app_volume {
            self.capabilities.detail.clone()
        } else {
            None
        }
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

pub(super) fn app_color(index: usize) -> &'static str {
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
