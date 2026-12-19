//! Stored device and app settings and their file locations.

#[allow(clippy::wildcard_imports)]
use super::*;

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
    pub(super) device_profiles: BTreeMap<String, Option<String>>,
    pub(super) active_route_id: Option<String>,
    pub(super) ab_pair: Vec<String>,
    /// Software volume `0.0..=1.0` for outputs without hardware volume.
    #[serde(default = "unity_level")]
    pub(super) software_volume: f32,
    /// The build the Accessibility prompt was last shown for. A rebuild gets a
    /// new code signature, which loses the grant, so each build may prompt once.
    #[serde(default)]
    pub(super) media_keys_prompted_build: Option<String>,
    /// The login item value Neutrafi last applied. A user switching it off in
    /// the system settings must not get it switched on again at each start.
    #[serde(default)]
    pub(super) launch_at_login_applied: Option<bool>,
    /// The first Close has explained that Neutrafi keeps running in the tray.
    #[serde(default)]
    pub(super) tray_close_notice_shown: bool,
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
            tray_close_notice_shown: false,
        }
    }
}

impl DeviceSettings {
    pub(super) fn load(path: &Path) -> Result<Self, SettingsError> {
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

    pub(super) fn save(&self, path: &Path) -> Result<(), SettingsError> {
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

    pub(super) fn save(&self, path: &Path) -> Result<(), SettingsError> {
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

pub(super) fn device_settings_path(app: &AppHandle) -> Result<PathBuf, CommandError> {
    Ok(database_dir(app)?.join("state.json"))
}

pub(super) fn apps_settings_path(app: &AppHandle) -> Result<PathBuf, CommandError> {
    Ok(database_dir(app)?.join("apps.json"))
}

// ---------------------------------------------------------------------------
// UI-facing output model
// ---------------------------------------------------------------------------
