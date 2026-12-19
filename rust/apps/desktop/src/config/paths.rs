use super::{fs, Deserialize, DiagnosticsConfig, Path, PathBuf};

/// `$XDG_CONFIG_HOME/neutrafi/config.toml`, else `~/.config/neutrafi/config.toml`,
/// on Linux and macOS; relative XDG values are ignored per the XDG spec.
/// `%APPDATA%\neutrafi\config.toml` on Windows. `NEUTRAFI_CONFIG` overrides.
pub fn config_path_from(env: &dyn Fn(&str) -> Option<String>) -> PathBuf {
    if let Some(path) = env("NEUTRAFI_CONFIG").filter(|value| !value.is_empty()) {
        return PathBuf::from(path);
    }
    #[cfg(windows)]
    {
        if let Some(appdata) = env("APPDATA").filter(|value| !value.is_empty()) {
            return PathBuf::from(appdata).join("neutrafi").join("config.toml");
        }
        if let Some(home) = env("USERPROFILE").or_else(|| env("HOME")) {
            return PathBuf::from(home).join("AppData/Roaming/neutrafi/config.toml");
        }
        PathBuf::from("neutrafi/config.toml")
    }
    #[cfg(not(windows))]
    {
        if let Some(xdg) = env("XDG_CONFIG_HOME")
            .map(PathBuf::from)
            .filter(|path| path.is_absolute())
        {
            return xdg.join("neutrafi/config.toml");
        }
        if let Some(home) = env("HOME").filter(|value| !value.is_empty()) {
            return PathBuf::from(home).join(".config/neutrafi/config.toml");
        }
        PathBuf::from(".config/neutrafi/config.toml")
    }
}

pub fn config_path() -> PathBuf {
    config_path_from(&|key| std::env::var(key).ok())
}

#[derive(Deserialize, Default)]
#[serde(default)]
pub(super) struct StartupConfig {
    pub(super) diagnostics: DiagnosticsConfig,
}

/// The `[diagnostics]` table, read before Tauri starts so the log level is
/// known from the first line. A missing file means the defaults; a malformed
/// one returns its problem and the caller keeps the defaults.
pub fn startup_diagnostics(path: &Path) -> Result<DiagnosticsConfig, String> {
    match fs::read_to_string(path) {
        Ok(text) => toml_edit::de::from_str::<StartupConfig>(&text)
            .map(|config| config.diagnostics)
            .map_err(|error| error.to_string()),
        Err(_) => Ok(DiagnosticsConfig::default()),
    }
}
