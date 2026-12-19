use super::{Path, PathBuf, SOCKET_ENV, SOCKET_FILE};
#[cfg(windows)]
use crate::local_ipc;

pub fn socket_path(app_data_dir: &Path) -> PathBuf {
    if let Some(path) = std::env::var_os(SOCKET_ENV) {
        return PathBuf::from(path);
    }
    #[cfg(target_os = "linux")]
    if let Some(path) = runtime_socket_path(std::env::var_os("XDG_RUNTIME_DIR")) {
        return path;
    }
    #[cfg(windows)]
    {
        let _ = app_data_dir;
        local_ipc::windows_default_pipe_path("control-ipc").unwrap_or_default()
    }
    #[cfg(not(windows))]
    app_data_dir.join("run").join(SOCKET_FILE)
}

#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
pub(crate) fn runtime_socket_path(runtime_dir: Option<std::ffi::OsString>) -> Option<PathBuf> {
    runtime_dir
        .map(PathBuf::from)
        .filter(|dir| dir.is_absolute())
        .map(|dir| dir.join("com.neutrafi.eq").join(SOCKET_FILE))
}

/// Default endpoint used by the CLI before Tauri starts. It mirrors Tauri's
/// app-data directory for `com.neutrafi.eq` on macOS and Linux; Windows uses
/// the current-user named pipe.
pub fn default_socket_path() -> Option<PathBuf> {
    if let Some(path) = std::env::var_os(SOCKET_ENV) {
        return Some(PathBuf::from(path));
    }
    #[cfg(target_os = "linux")]
    {
        linux_default_socket_path(|name| std::env::var_os(name))
    }
    #[cfg(target_os = "macos")]
    {
        let home = std::env::var_os("HOME")?;
        Some(
            PathBuf::from(home)
                .join("Library")
                .join("Application Support")
                .join("com.neutrafi.eq")
                .join("run")
                .join(SOCKET_FILE),
        )
    }
    #[cfg(windows)]
    {
        local_ipc::windows_default_pipe_path("control-ipc").ok()
    }
    #[cfg(not(any(target_os = "macos", target_os = "linux", windows)))]
    {
        None
    }
}

#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
pub(super) fn linux_default_socket_path(
    var: impl Fn(&str) -> Option<std::ffi::OsString>,
) -> Option<PathBuf> {
    let absolute = |name| {
        var(name)
            .map(PathBuf::from)
            .filter(|path| path.is_absolute())
    };
    if let Some(runtime) = absolute("XDG_RUNTIME_DIR") {
        return Some(runtime.join("com.neutrafi.eq").join(SOCKET_FILE));
    }
    let data = match absolute("XDG_DATA_HOME") {
        Some(data) => data,
        None => PathBuf::from(var("HOME")?).join(".local").join("share"),
    };
    Some(data.join("com.neutrafi.eq").join("run").join(SOCKET_FILE))
}
