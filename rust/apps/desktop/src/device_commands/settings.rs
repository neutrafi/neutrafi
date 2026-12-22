//! Stored device and app settings and their file locations.

#[allow(clippy::wildcard_imports)]
use super::*;
use serde::de::DeserializeOwned;

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct StoredRoute {
    pub(super) id: String,
    pub(super) name: String,
    pub(super) device_id: String,
    pub(super) left_channel: u32,
    pub(super) right_channel: u32,
    pub(super) mode: String,
    pub(super) trim_db: f64,
    pub(super) balance: i32,
    #[serde(default, flatten)]
    pub(super) extra: BTreeMap<String, serde_json::Value>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct StoredDestination {
    pub(super) route_id: String,
    pub(super) muted: bool,
    pub(super) trim_db: f64,
    #[serde(default, flatten)]
    pub(super) extra: BTreeMap<String, serde_json::Value>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct StoredGroup {
    pub(super) id: String,
    pub(super) name: String,
    pub(super) sample_rate: f64,
    pub(super) destinations: Vec<StoredDestination>,
    pub(super) playing: bool,
    /// Why playback stopped on its own, or which destinations a degraded
    /// group left out. Cleared by the next Play or Stop.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) notice: Option<String>,
    #[serde(default, flatten)]
    pub(super) extra: BTreeMap<String, serde_json::Value>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub(super) struct DeviceSettings {
    pub(super) routes: Vec<StoredRoute>,
    pub(super) groups: Vec<StoredGroup>,
    pub(super) active_route_id: Option<String>,
    /// The route each output was used with last, by device uid. An output comes
    /// back with it, also when its channels were gone for a while.
    pub(super) last_routes: BTreeMap<String, String>,
    pub(super) compare_pair: Vec<String>,
    /// Software volume `0.0..=1.0` for outputs without hardware volume.
    #[serde(default = "unity_level")]
    pub(super) software_volume: f32,
    /// The login item value Neutrafi last applied. A user switching it off in
    /// the system settings must not get it switched on again at each start.
    #[serde(default)]
    pub(super) launch_at_login_applied: Option<bool>,
    /// The program that login item starts.
    #[serde(default)]
    pub(super) launch_at_login_program: Option<String>,
    /// The first Close has explained that Neutrafi keeps running in the tray.
    #[serde(default)]
    pub(super) tray_close_notice_shown: bool,
    /// First launch explained why macOS asks about system audio, or audio ran
    /// before. Neutrafi starts audio by itself only after that.
    #[serde(default)]
    pub(super) system_audio_explained: bool,
}

fn unity_level() -> f32 {
    1.0
}

impl Default for DeviceSettings {
    fn default() -> Self {
        Self {
            routes: Vec::new(),
            groups: Vec::new(),
            active_route_id: None,
            last_routes: BTreeMap::new(),
            compare_pair: Vec::new(),
            software_volume: unity_level(),
            launch_at_login_applied: None,
            launch_at_login_program: None,
            tray_close_notice_shown: false,
            system_audio_explained: false,
        }
    }
}

/// Read a settings file. A missing one gives defaults. So does a damaged one,
/// which is copied to `<name>.json.bad` first: the next save replaces it.
fn load_json<T: Default + DeserializeOwned>(path: &Path) -> Result<T, SettingsError> {
    let bytes = match fs::read(path) {
        Ok(bytes) => bytes,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(T::default()),
        Err(error) => return Err(SettingsError::Io(error)),
    };
    serde_json::from_slice(&bytes).or_else(|error| {
        let kept = path.with_extension("json.bad");
        tracing::warn!(
            "settings {} are unreadable ({error}); using defaults and keeping them as {}",
            path.display(),
            kept.display()
        );
        if let Err(error) = fs::write(&kept, &bytes) {
            tracing::warn!("could not keep the unreadable settings: {error}");
        }
        Ok(T::default())
    })
}

fn save_json(settings: &impl Serialize, path: &Path) -> Result<(), SettingsError> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    let text = serde_json::to_string_pretty(settings)?;
    let temporary = path.with_extension("json.tmp");
    fs::write(&temporary, format!("{text}\n"))?;
    fs::rename(&temporary, path)?;
    Ok(())
}

impl DeviceSettings {
    pub(super) fn load(path: &Path) -> Result<Self, SettingsError> {
        load_json(path)
    }

    pub(super) fn save(&self, path: &Path) -> Result<(), SettingsError> {
        save_json(self, path)
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct StoredAppLevel {
    pub(super) identifier: String,
    pub(super) name: String,
    pub(super) level: u32,
    pub(super) muted: bool,
    #[serde(default, flatten)]
    pub(super) extra: BTreeMap<String, serde_json::Value>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub(super) struct AppsSettings {
    pub(super) apps: Vec<StoredAppLevel>,
}

impl AppsSettings {
    pub(super) fn load(path: &Path) -> Result<Self, SettingsError> {
        load_json(path)
    }

    pub(super) fn save(&self, path: &Path) -> Result<(), SettingsError> {
        save_json(self, path)
    }
}

fn database_dir(app: &AppHandle) -> Result<PathBuf, CommandError> {
    app.path()
        .app_data_dir()
        .map(|root| root.join("devices"))
        .map_err(|error| CommandError::internal(format!("app data directory: {error}")))
}

/// The profile each output was given before every output had its own sound, by
/// device uid. Read once, when `sound.json` is made from it.
pub(crate) fn old_corrections(app: &AppHandle) -> BTreeMap<String, String> {
    device_settings_path(app)
        .ok()
        .and_then(|path| fs::read_to_string(path).ok())
        .map(|text| read_old_corrections(&text))
        .unwrap_or_default()
}

pub(super) fn read_old_corrections(text: &str) -> BTreeMap<String, String> {
    #[derive(Default, Deserialize)]
    #[serde(rename_all = "camelCase", default)]
    struct Old {
        device_profiles: BTreeMap<String, Option<String>>,
    }
    serde_json::from_str::<Old>(text)
        .unwrap_or_default()
        .device_profiles
        .into_iter()
        .filter_map(|(output, profile)| Some((output, profile?)))
        .collect()
}

pub(super) fn device_settings_path(app: &AppHandle) -> Result<PathBuf, CommandError> {
    Ok(database_dir(app)?.join("state.json"))
}

pub(super) fn apps_settings_path(app: &AppHandle) -> Result<PathBuf, CommandError> {
    Ok(database_dir(app)?.join("apps.json"))
}

// ---------------------------------------------------------------------------
// UI-facing output model
// ---------------------------------------------------------------------------
