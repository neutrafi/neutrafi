//! User preferences in one hand-editable TOML file: typed defaults, serde
//! validation, format-preserving saves and a folder watcher for outside edits.
//! A malformed file keeps the last good settings and is never overwritten.
use crate::CommandError;
use notify::{RecursiveMode, Watcher};
use serde::{de, Deserialize, Deserializer, Serialize};
use std::collections::BTreeMap;
use std::{
    fmt, fs,
    io::Write,
    path::{Path, PathBuf},
    sync::atomic::{AtomicU64, Ordering},
    sync::{Arc, Mutex, MutexGuard},
    time::Duration,
};
use tauri::{AppHandle, Emitter, Manager, State};
use toml_edit::{DocumentMut, Item, TableLike, Value};
pub const CONFIG_EVENT: &str = "config://changed";
const CONFIG_VERSION: u32 = 1;
/// Where the icon of the app sits, as this system calls it.
#[cfg(target_os = "macos")]
macro_rules! icon_place {
    () => {
        "menu bar"
    };
}
#[cfg(not(target_os = "macos"))]
macro_rules! icon_place {
    () => {
        "tray"
    };
}
pub(crate) const TEMPLATE: &str = concat!(
    r##"# Neutrafi user preferences. Changes apply live.
# Edit by hand or from the app; unknown keys are kept.
version = 1

[appearance]
# system, light or dark.
theme = "system"
# Accent colour as #RRGGBB.
accent = "#111111"
# 0 to 100.
contrast = 0
# comfortable or compact.
density = "comfortable"
# Window glass, 0 (solid) to 100 (clear glass).
transparency = 70

[general]
# Months between re-measure reminders: 0 (off), 1, 3 or 6.
reminder_months = 3
# Open Neutrafi hidden in the "##,
    icon_place!(),
    r##" when you log in.
launch_at_login = false

[outputs]
follow_system_output = true
# system, priority, builtin, previous or silence.
fallback = "system"
# Outputs to try first when fallback = "priority", highest first.
# Each entry is a table with a name and an optional id:
# priority = [{ name = "Desk Speakers", id = "..." }]
priority = []
return_when_reappears = false
# macOS and Linux: while Neutrafi is off, it leaves the audio path so apps play straight to the output. On macOS, per-app levels pause meanwhile.
bit_perfect_when_off = false

[volume_keys]
enabled = true
# macOS: Neutrafi takes over all volume keys, for steps of 2 % and one display on every output. macOS then asks for a larger permission. When false, macOS changes the outputs that have their own volume.
take_over = false

[remote]
# Start Remote with the app and reopen the local-network port.
enabled = false

[eq]
# Search online for headphone EQ files. Off by default. Only sources that have given permission can be searched.
online_search = false

[apps]
ducking = true
# Duck level, 0 to 100.
duck_level = 35
# App identifiers whose audio ducks the other apps.
talk_apps = ["us.zoom.xos", "com.apple.FaceTime", "com.microsoft.teams2", "com.microsoft.teams"]
# Apps shown in the Apps list even when they are not playing. Each entry has a name and identifier.
pinned_apps = []
# Apps hidden from the Apps list. Each entry has a name and identifier.
hidden_apps = []
# Apps that Neutrafi leaves alone. Each entry has a name and identifier.
excluded_apps = []

[hud]
# Show the volume display at the bottom of the screen when the volume or mute changes, or when a volume key or shortcut fails.
osd = true

[window]
# "neutrafi" (our own, the default) or "system" (the native title bar of the operating system).
title_bar = "neutrafi"
# "auto" (the default), "left" or "right". Auto follows the desktop on Linux.
buttons = "auto"

[diagnostics]
# info (the default) or debug. Debug writes more detail to the log folder.
# Restart Neutrafi to apply. The NEUTRAFI_LOG environment variable overrides it.
log_level = "info"

[shortcuts]
# "Ctrl+Alt+O" = "output next"
# "Ctrl+Alt+1" = "output set 'Desk Speakers'"
# "Ctrl+Alt+B" = "toggle"
"##
);
mod types;
pub use types::*;

mod deserialize;
pub(crate) use deserialize::*;

mod problems;
pub use problems::*;

impl From<ConfigProblem> for CommandError {
    fn from(problem: ConfigProblem) -> Self {
        CommandError {
            code: problem.code,
            message: problem.message,
            line: problem.line,
        }
    }
}
mod manager;
pub use manager::*;

mod paths;
pub use paths::*;

mod persist;
pub(crate) use persist::*;

#[cfg(test)]
mod tests;
