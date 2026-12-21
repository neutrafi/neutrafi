//! Host-level commands for Settings and onboarding: app info, OS permission
//! status, OS settings deep links, an allow-listed "open the source page" link
//! and the installed-plugin scan.
//!
//! Nothing here touches audio or profiles. Each command reports what the OS
//! actually says and returns `unknown`/`unsupported` rather than guessing.

use crate::CommandError;
use serde::Serialize;
use std::path::{Path, PathBuf};

/// Public source repository; defined once in `nf-profile`.
use nf_profile::SOURCE_URL;

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct HostInfo {
    pub version: String,
    pub platform: String,
    pub license: String,
    pub source_url: String,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct HostPermissions {
    /// `authorized | denied | restricted | notDetermined | unknown | unsupported`.
    pub microphone: String,
    /// macOS exposes no query for the system-audio tap permission without
    /// creating a tap (which prompts), so this is `unknown` on macOS and
    /// `unsupported` elsewhere. It is never reported as granted.
    pub system_audio: String,
    pub platform: String,
    /// True when `host_open_system_settings` can open a privacy pane here.
    pub can_open_settings: bool,
    /// Live correction: macOS 14.2 or newer, or a PipeWire server on Linux.
    pub live_correction: bool,
    /// Room measurement: macOS 14.2 or newer, or a PipeWire server on Linux.
    /// Windows gets it in a later task.
    pub room_measurement: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PluginInstall {
    /// `AU`, `VST3` or `CLAP`.
    pub format: String,
    pub path: String,
    /// `user` or `system`.
    pub scope: String,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PluginStatus {
    pub platform: String,
    pub installed: Vec<PluginInstall>,
    pub scanned_paths: Vec<String>,
}

fn platform_name() -> &'static str {
    if cfg!(target_os = "macos") {
        "macos"
    } else if cfg!(windows) {
        "windows"
    } else {
        "linux"
    }
}

/// One folder to scan: where, which bundle extension, and which format/scope.
#[derive(Debug, Clone)]
pub struct ScanRoot {
    pub dir: PathBuf,
    pub extension: &'static str,
    pub format: &'static str,
    pub scope: &'static str,
}

fn root(
    dir: PathBuf,
    extension: &'static str,
    format: &'static str,
    scope: &'static str,
) -> ScanRoot {
    ScanRoot {
        dir,
        extension,
        format,
        scope,
    }
}

/// Scan `roots` for plugin bundles whose file name contains "neutrafi"
/// (case-insensitive) and whose extension matches the root. Missing folders
/// are skipped; results are sorted for stable output.
pub fn scan_plugins(roots: &[ScanRoot]) -> Vec<PluginInstall> {
    let mut found = Vec::new();
    for root in roots {
        let Ok(entries) = std::fs::read_dir(&root.dir) else {
            continue;
        };
        let suffix = format!(".{}", root.extension);
        for entry in entries.flatten() {
            let path = entry.path();
            let Some(name) = path.file_name().and_then(|n| n.to_str()) else {
                continue;
            };
            let lower = name.to_ascii_lowercase();
            if lower.contains("neutrafi") && lower.ends_with(&suffix) {
                found.push(PluginInstall {
                    format: root.format.to_string(),
                    path: path.display().to_string(),
                    scope: root.scope.to_string(),
                });
            }
        }
    }
    found.sort_by(|a, b| (&a.format, &a.path).cmp(&(&b.format, &b.path)));
    found
}

/// Platform plugin folders. `home` and the env lookup are injected for tests.
pub fn default_roots(home: Option<&Path>, env: &dyn Fn(&str) -> Option<String>) -> Vec<ScanRoot> {
    let mut roots = Vec::new();
    if cfg!(target_os = "macos") {
        let sys = Path::new("/Library/Audio/Plug-Ins");
        roots.push(root(sys.join("Components"), "component", "AU", "system"));
        roots.push(root(sys.join("VST3"), "vst3", "VST3", "system"));
        roots.push(root(sys.join("CLAP"), "clap", "CLAP", "system"));
        if let Some(home) = home {
            let user = home.join("Library/Audio/Plug-Ins");
            roots.push(root(user.join("Components"), "component", "AU", "user"));
            roots.push(root(user.join("VST3"), "vst3", "VST3", "user"));
            roots.push(root(user.join("CLAP"), "clap", "CLAP", "user"));
        }
    } else if cfg!(windows) {
        if let Some(common) = env("CommonProgramFiles") {
            let common = PathBuf::from(common);
            roots.push(root(common.join("VST3"), "vst3", "VST3", "system"));
            roots.push(root(common.join("CLAP"), "clap", "CLAP", "system"));
        }
        if let Some(local) = env("LOCALAPPDATA") {
            let base = PathBuf::from(local).join("Programs/Common");
            roots.push(root(base.join("VST3"), "vst3", "VST3", "user"));
            roots.push(root(base.join("CLAP"), "clap", "CLAP", "user"));
        }
    } else {
        roots.push(root("/usr/lib/vst3".into(), "vst3", "VST3", "system"));
        roots.push(root("/usr/lib/clap".into(), "clap", "CLAP", "system"));
        if let Some(home) = home {
            roots.push(root(home.join(".vst3"), "vst3", "VST3", "user"));
            roots.push(root(home.join(".clap"), "clap", "CLAP", "user"));
        }
    }
    roots
}

fn home_dir() -> Option<PathBuf> {
    std::env::var_os("HOME")
        .or_else(|| std::env::var_os("USERPROFILE"))
        .map(PathBuf::from)
}

#[tauri::command]
pub fn host_app_info() -> HostInfo {
    HostInfo {
        version: env!("CARGO_PKG_VERSION").to_string(),
        platform: platform_name().to_string(),
        license: "AGPL-3.0-only".to_string(),
        source_url: SOURCE_URL.to_string(),
    }
}

#[tauri::command]
pub fn host_permissions() -> HostPermissions {
    #[cfg(target_os = "macos")]
    let (microphone, system_audio) = (
        nf_measure::permission_status().as_str().to_string(),
        "unknown".to_string(),
    );
    #[cfg(not(target_os = "macos"))]
    let (microphone, system_audio) = ("unsupported".to_string(), "unsupported".to_string());
    HostPermissions {
        microphone,
        system_audio,
        platform: platform_name().to_string(),
        can_open_settings: cfg!(any(target_os = "macos", windows)),
        live_correction: live_correction_supported(),
        room_measurement: room_measurement_supported(),
    }
}

#[cfg_attr(target_os = "linux", allow(dead_code))]
fn version_at_least(version: &str, major: u32, minor: u32) -> bool {
    let mut parts = version.trim().split('.');
    let parsed_major = parts.next().and_then(|part| part.parse::<u32>().ok());
    let parsed_minor = parts
        .next()
        .and_then(|part| part.parse::<u32>().ok())
        .unwrap_or(0);
    match parsed_major {
        Some(value) if value != major => value > major,
        Some(_) => parsed_minor >= minor,
        None => false,
    }
}

#[cfg_attr(target_os = "linux", allow(dead_code))]
fn macos_version() -> Option<String> {
    if cfg!(target_os = "macos") {
        std::process::Command::new("/usr/bin/sw_vers")
            .arg("-productVersion")
            .output()
            .ok()
            .filter(|output| output.status.success())
            .map(|output| String::from_utf8_lossy(&output.stdout).trim().to_string())
            .filter(|version| !version.is_empty())
    } else {
        None
    }
}

/// Read once: the tray and toggles ask often, and the OS version cannot change.
/// On Linux only a positive answer is kept: the sound server may start later.
pub(crate) fn live_correction_supported() -> bool {
    #[cfg(target_os = "linux")]
    {
        static PIPEWIRE: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
        if PIPEWIRE.load(std::sync::atomic::Ordering::Relaxed) {
            return true;
        }
        let available = nf_audio_linux::available();
        PIPEWIRE.store(available, std::sync::atomic::Ordering::Relaxed);
        available
    }
    #[cfg(not(target_os = "linux"))]
    {
        static SUPPORTED: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
        *SUPPORTED.get_or_init(|| {
            macos_version().is_some_and(|version| version_at_least(&version, 14, 2))
        })
    }
}

/// Room measurement runs on the platforms with a measurement backend installed.
/// Windows keeps saying it is unavailable until its backend is wired.
pub(crate) fn room_measurement_supported() -> bool {
    room_measurement_supported_for(platform_name(), live_correction_supported())
}

fn room_measurement_supported_for(platform: &str, live_correction: bool) -> bool {
    matches!(platform, "macos" | "linux") && live_correction
}

/// Deep link target for an OS privacy pane. `None` means "not supported here".
pub fn settings_link(pane: &str) -> Option<&'static str> {
    if cfg!(target_os = "macos") {
        match pane {
            "microphone" => {
                Some("x-apple.systempreferences:com.apple.preference.security?Privacy_Microphone")
            }
            "systemAudio" => {
                Some("x-apple.systempreferences:com.apple.preference.security?Privacy_AudioCapture")
            }
            "accessibility" => Some(
                "x-apple.systempreferences:com.apple.preference.security?Privacy_Accessibility",
            ),
            _ => None,
        }
    } else if cfg!(windows) {
        match pane {
            // Windows has no system-audio privacy pane: that row has no button.
            "microphone" => Some("ms-settings:privacy-microphone"),
            // Buffer size and bit depth are set on the device's Sound settings page.
            "sound" => Some("ms-settings:sound"),
            _ => None,
        }
    } else {
        None
    }
}

pub(crate) fn open_target(target: &str) -> Result<(), CommandError> {
    #[cfg(target_os = "macos")]
    let result = std::process::Command::new("open").arg(target).status();
    // `cmd /C start` would end the URL at the first `&` of its query string.
    #[cfg(windows)]
    let result = std::process::Command::new("rundll32")
        .args(["url.dll,FileProtocolHandler", target])
        .status();
    #[cfg(not(any(target_os = "macos", windows)))]
    let result = std::process::Command::new("xdg-open").arg(target).status();
    match result {
        Ok(status) if status.success() => Ok(()),
        Ok(status) => Err(CommandError::new(
            "host.open_failed",
            format!("the system opener exited with {status}"),
        )),
        Err(error) => Err(CommandError::new("host.open_failed", error.to_string())),
    }
}

#[tauri::command]
pub fn host_open_system_settings(pane: String) -> Result<(), CommandError> {
    let link = settings_link(&pane).ok_or_else(|| {
        CommandError::new(
            "host.unsupported",
            "Opening this settings pane is not supported on this system.",
        )
    })?;
    open_target(link)
}

/// Only the project source page may be opened; arbitrary URLs are refused.
pub fn is_allowed_url(url: &str) -> bool {
    url == SOURCE_URL
        || url
            .strip_prefix(SOURCE_URL)
            .is_some_and(|rest| rest.starts_with('/'))
}

#[tauri::command]
pub fn host_open_url(url: String) -> Result<(), CommandError> {
    if !is_allowed_url(&url) {
        return Err(CommandError::new(
            "host.url_refused",
            "Only the Neutrafi source page can be opened from the app.",
        ));
    }
    open_target(&url)
}

#[tauri::command]
pub fn host_plugin_status() -> PluginStatus {
    let home = home_dir();
    let roots = default_roots(home.as_deref(), &|key| std::env::var(key).ok());
    PluginStatus {
        platform: platform_name().to_string(),
        installed: scan_plugins(&roots),
        scanned_paths: roots.iter().map(|r| r.dir.display().to_string()).collect(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    fn temp(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("nf-host-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).expect("temp dir");
        dir
    }

    #[test]
    fn scan_finds_only_neutrafi_bundles_with_the_right_extension() {
        let base = temp("scan");
        let vst3 = base.join("VST3");
        let clap = base.join("CLAP");
        fs::create_dir_all(vst3.join("Neutrafi Monitor Correction.vst3")).unwrap();
        fs::create_dir_all(vst3.join("Other.vst3")).unwrap();
        fs::create_dir_all(vst3.join("Neutrafi Notes.txt")).unwrap();
        fs::create_dir_all(&clap).unwrap();
        fs::write(clap.join("neutrafi-monitor.clap"), "").unwrap();
        let roots = vec![
            root(vst3, "vst3", "VST3", "user"),
            root(clap, "clap", "CLAP", "system"),
            root(base.join("missing"), "component", "AU", "user"),
        ];
        let found = scan_plugins(&roots);
        assert_eq!(found.len(), 2, "{found:?}");
        assert_eq!(found[0].format, "CLAP");
        assert_eq!(found[0].scope, "system");
        assert_eq!(found[1].format, "VST3");
        assert!(found[1].path.ends_with("Neutrafi Monitor Correction.vst3"));
        let _ = fs::remove_dir_all(base);
    }

    #[test]
    fn empty_or_missing_folders_find_nothing() {
        let base = temp("empty");
        let roots = vec![root(base.clone(), "clap", "CLAP", "user")];
        assert!(scan_plugins(&roots).is_empty());
        let _ = fs::remove_dir_all(base);
    }

    #[test]
    fn default_roots_cover_each_format_for_the_current_platform() {
        let home = temp("home");
        let roots = default_roots(Some(&home), &|key| match key {
            "CommonProgramFiles" => Some("C:/Common".into()),
            "LOCALAPPDATA" => Some("C:/Local".into()),
            _ => None,
        });
        let formats: Vec<&str> = roots.iter().map(|r| r.format).collect();
        assert!(formats.contains(&"VST3") && formats.contains(&"CLAP"));
        if cfg!(target_os = "macos") {
            assert!(formats.contains(&"AU"));
            assert!(roots
                .iter()
                .any(|r| r.dir.ends_with("Library/Audio/Plug-Ins/Components")));
        }
        let _ = fs::remove_dir_all(home);
    }

    #[test]
    fn only_the_source_page_may_be_opened() {
        assert!(is_allowed_url(SOURCE_URL));
        assert!(is_allowed_url(&format!("{SOURCE_URL}/issues")));
        assert!(!is_allowed_url(&format!("{SOURCE_URL}-evil")));
        assert!(!is_allowed_url("file:///etc/passwd"));
        assert!(!is_allowed_url("https://example.com"));
    }

    #[test]
    fn unknown_settings_panes_are_refused() {
        assert!(settings_link("bogus").is_none());
        if cfg!(target_os = "macos") {
            assert!(settings_link("microphone").is_some());
        }
        if cfg!(windows) {
            assert!(settings_link("systemAudio").is_none());
            assert!(settings_link("sound").is_some());
        }
    }

    #[test]
    fn room_measurement_is_off_on_windows_even_if_live_correction_is_on() {
        assert!(!room_measurement_supported_for("windows", true));
        assert!(room_measurement_supported_for("macos", true));
        assert!(room_measurement_supported_for("linux", true));
        assert!(!room_measurement_supported_for("linux", false));
    }

    #[test]
    fn macos_version_gate_accepts_14_2_and_newer() {
        assert!(version_at_least("14.2", 14, 2));
        assert!(version_at_least("14.2.1", 14, 2));
        assert!(version_at_least("15.0", 14, 2));
        assert!(!version_at_least("14.1.9", 14, 2));
        assert!(!version_at_least("unknown", 14, 2));
    }
}
