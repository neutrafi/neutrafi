//! Default socket path and its resolution.
#![allow(clippy::wildcard_imports)]

use super::*;

/// Default socket path used by both the plugin and the desktop app.
///
/// Mirrors the Tauri app-data directory for `com.neutrafi.eq` plus `run`.
/// The desktop app passes its own `app_data_dir()` to the server, so this
/// function only needs to agree on macOS and Linux layouts. Linux prefers
/// `$XDG_RUNTIME_DIR/com.neutrafi.eq`, the per-user place for sockets.
pub fn default_socket_path() -> Option<PathBuf> {
    if let Some(path) = std::env::var_os(SOCKET_ENV) {
        return Some(PathBuf::from(path));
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
                .join("plugin-ipc.sock"),
        )
    }

    #[cfg(target_os = "linux")]
    {
        linux_socket_path(|name| std::env::var_os(name))
    }

    #[cfg(windows)]
    {
        windows_transport::default_path().ok()
    }

    #[cfg(not(any(target_os = "macos", target_os = "linux", windows)))]
    {
        None
    }
}

/// Linux endpoint: `$XDG_RUNTIME_DIR/com.neutrafi.eq/plugin-ipc.sock`, else
/// Tauri's app-data layout (`$XDG_DATA_HOME`, else `~/.local/share`). Relative
/// XDG values are ignored, as the XDG spec and Tauri's path resolver do. Pure
/// over `var` so the rules are tested on every host.
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
pub(super) fn linux_socket_path(
    var: impl Fn(&str) -> Option<std::ffi::OsString>,
) -> Option<PathBuf> {
    let absolute = |name| {
        var(name)
            .map(PathBuf::from)
            .filter(|path| path.is_absolute())
    };
    if let Some(runtime) = absolute("XDG_RUNTIME_DIR") {
        return Some(runtime.join("com.neutrafi.eq").join("plugin-ipc.sock"));
    }
    let data = match absolute("XDG_DATA_HOME") {
        Some(data) => data,
        None => PathBuf::from(var("HOME")?).join(".local").join("share"),
    };
    Some(
        data.join("com.neutrafi.eq")
            .join("run")
            .join("plugin-ipc.sock"),
    )
}
