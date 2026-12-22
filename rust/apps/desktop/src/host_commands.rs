//! Host-level commands for Settings and onboarding: app info, OS permission
//! status, OS settings deep links, an allow-listed "open the source page" link
//! and the installed-plugin scan.
//!
//! Nothing here touches audio or profiles. Each command reports what the OS
//! actually says and returns `unknown`/`unsupported` rather than guessing.

use crate::{AppHandle, CommandError};
use serde::Serialize;
use std::path::{Path, PathBuf};
use std::time::Duration;
#[cfg(target_os = "windows")]
use tauri::Manager;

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
    /// Live correction: macOS 14.2 or newer, PipeWire on Linux, or the Windows effect.
    pub live_correction: bool,
    /// Room measurement: the platforms with an installed measurement backend.
    pub room_measurement: bool,
    /// Whether Neutrafi can step out of the audio path when it is off.
    pub bit_perfect: bool,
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

/// The user's home folder. Windows sets `USERPROFILE` and usually no `HOME`.
pub(crate) fn home_dir() -> Option<PathBuf> {
    home_from(|name| std::env::var_os(name))
}

fn home_from(var: impl Fn(&str) -> Option<std::ffi::OsString>) -> Option<PathBuf> {
    ["HOME", "USERPROFILE"]
        .into_iter()
        .filter_map(var)
        .find(|value| !value.is_empty())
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
    #[cfg(target_os = "windows")]
    let (microphone, system_audio) = (
        nf_measure::permission_status().as_str().to_string(),
        "unsupported".to_string(),
    );
    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    let (microphone, system_audio) = ("unsupported".to_string(), "unsupported".to_string());
    HostPermissions {
        microphone,
        system_audio,
        platform: platform_name().to_string(),
        can_open_settings: cfg!(any(target_os = "macos", windows)),
        live_correction: live_correction_supported(),
        room_measurement: room_measurement_supported(),
        bit_perfect: cfg!(any(target_os = "macos", target_os = "linux")),
    }
}

pub(crate) fn version_at_least(version: &str, major: u32, minor: u32) -> bool {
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

/// `None` off macOS. Read once: callers ask often, and it cannot change while the app runs.
pub(crate) fn macos_version() -> Option<&'static str> {
    static VERSION: std::sync::OnceLock<Option<String>> = std::sync::OnceLock::new();
    VERSION
        .get_or_init(|| {
            if !cfg!(target_os = "macos") {
                return None;
            }
            std::process::Command::new("/usr/bin/sw_vers")
                .arg("-productVersion")
                .output()
                .ok()
                .filter(|output| output.status.success())
                .map(|output| String::from_utf8_lossy(&output.stdout).trim().to_string())
                .filter(|version| !version.is_empty())
        })
        .as_deref()
}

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
    #[cfg(target_os = "windows")]
    {
        true
    }
    #[cfg(not(any(target_os = "linux", target_os = "windows")))]
    {
        macos_version().is_some_and(|version| version_at_least(version, 14, 2))
    }
}

/// Room measurement runs on the platforms with a measurement backend installed
/// and live correction available (the Windows measurement suspends it).
pub(crate) fn room_measurement_supported() -> bool {
    room_measurement_supported_for(platform_name(), live_correction_supported())
}

fn room_measurement_supported_for(platform: &str, live_correction: bool) -> bool {
    matches!(platform, "macos" | "linux" | "windows") && live_correction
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
            "inputMonitoring" => {
                Some("x-apple.systempreferences:com.apple.preference.security?Privacy_ListenEvent")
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

/// Without a desktop service, `xdg-open` becomes the editor or browser it starts and ends only
/// when that is closed. An opener that still runs after this time has done its work.
const OPENER_WAIT: Duration = Duration::from_secs(3);

/// Open a file or link with the system's app for it. It can wait up to `OPENER_WAIT`: call it
/// from an async command, never on the main thread.
pub(crate) fn open_target(target: &str) -> Result<(), CommandError> {
    #[cfg(target_os = "macos")]
    let mut command = std::process::Command::new("open");
    // `cmd /C start` would end the URL at the first `&` of its query string.
    #[cfg(windows)]
    let mut command = std::process::Command::new("rundll32");
    #[cfg(windows)]
    command.arg("url.dll,FileProtocolHandler");
    #[cfg(not(any(target_os = "macos", windows)))]
    let mut command = std::process::Command::new("xdg-open");
    command.arg(target);
    run_opener(command, OPENER_WAIT)
}

fn run_opener(mut command: std::process::Command, wait: Duration) -> Result<(), CommandError> {
    let (sender, receiver) = std::sync::mpsc::channel();
    std::thread::spawn(move || sender.send(command.status()));
    match receiver.recv_timeout(wait) {
        Err(_) => Ok(()),
        Ok(Ok(status)) if status.success() => Ok(()),
        Ok(Ok(status)) => Err(CommandError::new(
            "host.open_failed",
            format!("the system opener exited with {status}"),
        )),
        Ok(Err(error)) => Err(CommandError::new("host.open_failed", error.to_string())),
    }
}

#[tauri::command(async)]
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

#[tauri::command(async)]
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

/// Explain and run the elevated Windows effect setup from the tray.
pub(crate) fn prompt_effect_setup(app: &AppHandle, output_id: &str, output_name: &str) {
    let app = app.clone();
    let id = output_id.to_string();
    let name = output_name.to_string();
    use tauri_plugin_dialog::DialogExt;
    let dialog_app = app.clone();
    let title_name = name.clone();
    app.dialog()
        .message(format!(
            "Windows will ask for an administrator and sound stops for a moment while Neutrafi sets up the effect on {title_name}."
        ))
        .title(format!("Set up Neutrafi on {title_name}?"))
        .kind(tauri_plugin_dialog::MessageDialogKind::Info)
        .buttons(
            tauri_plugin_dialog::MessageDialogButtons::OkCancelCustom(
                "Set up".to_string(),
                "Cancel".to_string(),
            ),
        )
        .show(move |confirmed| {
            if !confirmed {
                return;
            }
            let app = dialog_app.clone();
            let id = id.clone();
            let name = name.clone();
            tauri::async_runtime::spawn(async move {
                match effect_setup(app.clone(), id).await {
                    Ok(()) => {
                        app.dialog()
                            .message(format!("Neutrafi is set up on {name}."))
                            .title("Set up complete")
                            .kind(tauri_plugin_dialog::MessageDialogKind::Info)
                            .buttons(tauri_plugin_dialog::MessageDialogButtons::Ok)
                            .show(|_| {});
                    }
                    Err(error) => {
                        app.dialog()
                            .message(error.message)
                            .title("Set up failed")
                            .kind(tauri_plugin_dialog::MessageDialogKind::Warning)
                            .buttons(tauri_plugin_dialog::MessageDialogButtons::Ok)
                            .show(|_| {});
                    }
                }
            });
        });
}

/// Explain and set up the Windows effect for one render output. Windows asks
/// for an administrator; the wait happens off the UI thread.
#[tauri::command]
pub async fn effect_setup(app: AppHandle, output_id: String) -> Result<(), CommandError> {
    if nf_audio_windows::ids::render_guid(&output_id).is_none() {
        return Err(CommandError::new(
            "effect.invalid_output",
            "That is not a render output ID.",
        ));
    }
    let run_app = app.clone();
    let id = output_id.clone();
    tauri::async_runtime::spawn_blocking(move || run_effect_setup(&run_app, &id))
        .await
        .map_err(|error| CommandError::internal(format!("setup worker failed: {error}")))??;
    after_effect_setup(&app).await;
    Ok(())
}

#[cfg(windows)]
fn run_effect_setup(_app: &AppHandle, output_id: &str) -> Result<(), CommandError> {
    use std::os::windows::ffi::OsStrExt;
    use windows::core::PCWSTR;
    use windows::Win32::Foundation::CloseHandle;
    use windows::Win32::System::Threading::{GetExitCodeProcess, WaitForSingleObject, INFINITE};
    use windows::Win32::UI::Shell::{ShellExecuteExW, SEE_MASK_NOCLOSEPROCESS, SHELLEXECUTEINFOW};
    use windows::Win32::UI::WindowsAndMessaging::SW_HIDE;

    let exe = std::env::current_exe()
        .map_err(|error| CommandError::new("effect.setup_failed", error.to_string()))?;
    let exe_wide: Vec<u16> = exe.as_os_str().encode_wide().chain([0]).collect();
    // The id already passed `render_guid`; quotes keep the command unambiguous.
    let parameters = format!("effect setup --output \"{output_id}\"");
    let params_wide: Vec<u16> = parameters.encode_utf16().chain([0]).collect();
    let verb: Vec<u16> = "runas".encode_utf16().chain([0]).collect();
    let mut info = SHELLEXECUTEINFOW {
        cbSize: u32::try_from(std::mem::size_of::<SHELLEXECUTEINFOW>()).unwrap_or(0),
        fMask: SEE_MASK_NOCLOSEPROCESS,
        hwnd: windows::Win32::Foundation::HWND::default(),
        lpVerb: PCWSTR(verb.as_ptr()),
        lpFile: PCWSTR(exe_wide.as_ptr()),
        lpParameters: PCWSTR(params_wide.as_ptr()),
        nShow: SW_HIDE.0,
        ..Default::default()
    };
    // SAFETY: `info` is a live SHELLEXECUTEINFOW with NUL-terminated strings that outlive the call.
    let started = unsafe { ShellExecuteExW(&mut info) };
    if let Err(error) = started {
        let raw = error.code().0 as u32;
        if raw == 0x8007_04C7 || raw == 1223 {
            return Err(CommandError::new(
                "effect.setup_cancelled",
                "Setup was cancelled. Nothing changed.",
            ));
        }
        return Err(CommandError::new(
            "effect.setup_failed",
            format!("Windows could not start the setup: {error}"),
        ));
    }
    if info.hProcess.is_invalid() {
        return Err(CommandError::new(
            "effect.setup_failed",
            "Windows did not start the setup process.",
        ));
    }
    // SAFETY: `hProcess` is a live process handle from ShellExecuteExW.
    unsafe { WaitForSingleObject(info.hProcess, INFINITE) };
    let mut code = 0_u32;
    // SAFETY: `hProcess` is live and `code` is a writable u32.
    let read = unsafe { GetExitCodeProcess(info.hProcess, &raw mut code) };
    // SAFETY: the handle came from ShellExecuteExW and is closed once here.
    let _ = unsafe { CloseHandle(info.hProcess) };
    if let Err(error) = read {
        return Err(CommandError::new(
            "effect.setup_failed",
            format!("Windows could not read the setup result: {error}"),
        ));
    }
    if code == 0 {
        Ok(())
    } else {
        Err(CommandError::new(
            "effect.setup_failed",
            format!(
                "Windows effect setup failed (exit code {code}). See C:\\ProgramData\\Neutrafi\\effect\\logs\\setup.log."
            ),
        ))
    }
}

#[cfg(not(windows))]
fn run_effect_setup(_app: &AppHandle, _output_id: &str) -> Result<(), CommandError> {
    Err(CommandError::new(
        "effect.unsupported",
        "The Windows effect can only be set up on Windows.",
    ))
}

/// Refresh the session and status after setup finished, and start correction
/// when Neutrafi is on and no session is running.
async fn after_effect_setup(app: &AppHandle) {
    #[cfg(windows)]
    {
        let state = app.state::<crate::AppState>();
        let enabled = state
            .correction
            .lock()
            .map(|control| control.is_enabled())
            .unwrap_or(false);
        let running = state
            .live
            .lock()
            .map(|live| live.is_some())
            .unwrap_or(false);
        if running {
            crate::windows_audio::on_device_event(app);
        } else if enabled {
            let _ = crate::start_audio(app.clone(), app.state()).await;
        } else {
            let _ = tauri::Emitter::emit(app, crate::tray::AUDIO_EVENT, ());
            crate::tray::refresh(app);
        }
    }
    #[cfg(not(windows))]
    {
        let _ = app;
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

    #[cfg(unix)]
    #[test]
    fn an_opener_that_stays_open_does_not_hold_the_app() {
        let shell = |script: &str| {
            let mut command = std::process::Command::new("sh");
            command.args(["-c", script]);
            command
        };
        let started = std::time::Instant::now();
        run_opener(shell("sleep 5"), Duration::from_millis(50)).expect("the editor is open");
        assert!(started.elapsed() < Duration::from_secs(4));

        let wait = Duration::from_secs(4);
        run_opener(shell("true"), wait).expect("the opener ended well");
        let failed = run_opener(shell("exit 3"), wait).expect_err("no app for this file");
        assert_eq!(failed.code, "host.open_failed");
        let missing = std::process::Command::new("/no/such/opener");
        run_opener(missing, wait).expect_err("no opener");
    }

    #[test]
    fn the_home_folder_is_known_without_home_set() {
        let windows = |name: &str| (name == "USERPROFILE").then(|| r"C:\Users\sam".into());
        assert_eq!(home_from(windows), Some(PathBuf::from(r"C:\Users\sam")));
        let empty = |name: &str| (name == "HOME").then(std::ffi::OsString::new);
        assert_eq!(home_from(empty), None);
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
            assert!(settings_link("inputMonitoring").is_some());
        }
        if cfg!(windows) {
            assert!(settings_link("systemAudio").is_none());
            assert!(settings_link("sound").is_some());
        }
    }

    #[test]
    fn room_measurement_needs_live_correction_on_every_platform() {
        assert!(room_measurement_supported_for("windows", true));
        assert!(room_measurement_supported_for("macos", true));
        assert!(room_measurement_supported_for("linux", true));
        assert!(!room_measurement_supported_for("linux", false));
        assert!(!room_measurement_supported_for("windows", false));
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
