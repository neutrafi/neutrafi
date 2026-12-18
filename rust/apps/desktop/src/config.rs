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
const TEMPLATE: &str = r##"# Neutrafi user preferences. Changes apply live.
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
# Open Neutrafi hidden in the tray when you log in.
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

[volume_keys]
enabled = true

[remote]
# Start Remote with the app and reopen the local-network port.
enabled = false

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
# Apps that skip Correction. Each entry has a name and identifier.
excluded_apps = []

[hud]
# Show the volume display at the bottom of the screen when the output or volume changes.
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
# "Ctrl+Alt+B" = "correction toggle"
"##;
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Theme {
    System,
    Light,
    Dark,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Density {
    Comfortable,
    Compact,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum FallbackPolicy {
    System,
    Priority,
    Builtin,
    Previous,
    Silence,
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum LogLevel {
    #[default]
    Info,
    Debug,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum TitleBarMode {
    Neutrafi,
    System,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum WindowButtons {
    Auto,
    Left,
    Right,
}
impl FallbackPolicy {
    pub(crate) fn as_str(self) -> &'static str {
        match self {
            Self::System => "system",
            Self::Priority => "priority",
            Self::Builtin => "builtin",
            Self::Previous => "previous",
            Self::Silence => "silence",
        }
    }
}
fn de_percent<'de, D: Deserializer<'de>>(d: D) -> Result<u8, D::Error> {
    let value = i64::deserialize(d)?;
    if (0..=100).contains(&value) {
        Ok(value as u8)
    } else {
        Err(de::Error::custom("must be between 0 and 100"))
    }
}
fn de_reminder_months<'de, D: Deserializer<'de>>(d: D) -> Result<u8, D::Error> {
    let value = i64::deserialize(d)?;
    if matches!(value, 0 | 1 | 3 | 6) {
        Ok(value as u8)
    } else {
        Err(de::Error::custom("must be 0 (off), 1, 3 or 6"))
    }
}
fn normalize_accent(value: &str) -> Option<String> {
    let hex = value.trim().strip_prefix('#')?;
    if !hex.chars().all(|c| c.is_ascii_hexdigit()) {
        return None;
    }
    let expanded = match hex.len() {
        3 => hex.chars().flat_map(|c| [c, c]).collect::<String>(),
        6 => hex.to_string(),
        _ => return None,
    };
    Some(format!("#{}", expanded.to_ascii_uppercase()))
}
fn de_accent<'de, D: Deserializer<'de>>(d: D) -> Result<String, D::Error> {
    normalize_accent(&String::deserialize(d)?)
        .ok_or_else(|| de::Error::custom("must be a hex colour like #111111"))
}
fn de_non_empty<'de, D: Deserializer<'de>>(d: D) -> Result<String, D::Error> {
    let value = String::deserialize(d)?;
    if value.trim().is_empty() {
        Err(de::Error::custom("must not be empty"))
    } else {
        Ok(value)
    }
}
/// One shared identifier check for config, commands and backend input.
pub(crate) fn validate_app_identifier(value: &str) -> Result<(), String> {
    let length = value.chars().count();
    let valid = (1..=256).contains(&length)
        && value.trim() == value
        && !value.chars().any(char::is_control);
    if valid {
        Ok(())
    } else {
        Err(
            "must be 1 to 256 characters with no control characters or leading or trailing space"
                .to_string(),
        )
    }
}
fn de_identifier<'de, D: Deserializer<'de>>(d: D) -> Result<String, D::Error> {
    let value = String::deserialize(d)?;
    validate_app_identifier(&value).map_err(de::Error::custom)?;
    Ok(value)
}
fn de_talk_apps<'de, D: Deserializer<'de>>(d: D) -> Result<Vec<String>, D::Error> {
    let values = Vec::<String>::deserialize(d)?;
    if values.iter().any(|value| value.trim().is_empty()) {
        Err(de::Error::custom("entries must not be empty"))
    } else {
        Ok(values)
    }
}
fn de_version<'de, D: Deserializer<'de>>(d: D) -> Result<u32, D::Error> {
    let value = u32::deserialize(d)?;
    if value == CONFIG_VERSION {
        Ok(value)
    } else {
        Err(de::Error::custom(format!(
            "must be {CONFIG_VERSION}; this build does not read version {value}"
        )))
    }
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct AppearanceConfig {
    pub theme: Theme,
    #[serde(deserialize_with = "de_accent")]
    pub accent: String,
    #[serde(deserialize_with = "de_percent")]
    pub contrast: u8,
    pub density: Density,
    #[serde(deserialize_with = "de_percent")]
    pub transparency: u8,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct GeneralConfig {
    #[serde(deserialize_with = "de_reminder_months")]
    pub reminder_months: u8,
    pub launch_at_login: bool,
}
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct PriorityOutput {
    #[serde(deserialize_with = "de_non_empty")]
    pub name: String,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "de_optional_id"
    )]
    pub id: Option<String>,
}
fn de_optional_id<'de, D: Deserializer<'de>>(d: D) -> Result<Option<String>, D::Error> {
    match Option::<String>::deserialize(d)? {
        Some(value) if value.trim().is_empty() => Err(de::Error::custom("must not be empty")),
        other => Ok(other),
    }
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct OutputsConfig {
    pub follow_system_output: bool,
    pub fallback: FallbackPolicy,
    pub priority: Vec<PriorityOutput>,
    pub return_when_reappears: bool,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct VolumeKeysConfig {
    pub enabled: bool,
}
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExcludedApp {
    #[serde(deserialize_with = "de_non_empty")]
    pub name: String,
    #[serde(deserialize_with = "de_identifier")]
    pub identifier: String,
}
pub const DEFAULT_TALK_APPS: [&str; 4] = [
    "us.zoom.xos",
    "com.apple.FaceTime",
    "com.microsoft.teams2",
    "com.microsoft.teams",
];
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct AppsConfig {
    pub ducking: bool,
    #[serde(deserialize_with = "de_percent")]
    pub duck_level: u8,
    #[serde(deserialize_with = "de_talk_apps")]
    pub talk_apps: Vec<String>,
    pub pinned_apps: Vec<ExcludedApp>,
    pub hidden_apps: Vec<ExcludedApp>,
    pub excluded_apps: Vec<ExcludedApp>,
}
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
#[serde(transparent)]
pub struct ShortcutsConfig(pub BTreeMap<String, String>);
impl<'de> Deserialize<'de> for ShortcutsConfig {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        struct ShortcutsVisitor;
        impl<'de> serde::de::Visitor<'de> for ShortcutsVisitor {
            type Value = ShortcutsConfig;
            fn expecting(&self, formatter: &mut fmt::Formatter) -> fmt::Result {
                formatter.write_str("a table of key combinations to commands")
            }
            fn visit_map<A: serde::de::MapAccess<'de>>(
                self,
                mut map: A,
            ) -> Result<Self::Value, A::Error> {
                let mut entries = BTreeMap::new();
                let mut seen = BTreeMap::<String, String>::new();
                while let Some((raw_key, command)) = map.next_entry::<String, String>()? {
                    let (canonical, _) = crate::shortcuts::validate_entry(&raw_key, &command)
                        .map_err(de::Error::custom)?;
                    if let Some(previous) = seen.get(&canonical) {
                        return Err(de::Error::custom(format!(
                            "`{raw_key}` and `{previous}` set the same shortcut"
                        )));
                    }
                    seen.insert(canonical.clone(), raw_key);
                    entries.insert(canonical, command);
                }
                Ok(ShortcutsConfig(entries))
            }
        }
        d.deserialize_map(ShortcutsVisitor)
    }
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct HudConfig {
    pub osd: bool,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct RemoteConfig {
    pub enabled: bool,
}
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct DiagnosticsConfig {
    pub log_level: LogLevel,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct WindowConfig {
    pub title_bar: TitleBarMode,
    pub buttons: WindowButtons,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct UserConfig {
    #[serde(deserialize_with = "de_version")]
    pub version: u32,
    pub appearance: AppearanceConfig,
    pub general: GeneralConfig,
    pub outputs: OutputsConfig,
    pub volume_keys: VolumeKeysConfig,
    pub remote: RemoteConfig,
    pub apps: AppsConfig,
    pub hud: HudConfig,
    pub window: WindowConfig,
    pub diagnostics: DiagnosticsConfig,
    pub shortcuts: ShortcutsConfig,
}
macro_rules! defaults {
    ($ty:ty { $($field:ident: $value:expr),+ $(,)? }) => {
        impl Default for $ty { fn default() -> Self { Self { $($field: $value),+ } } }
    };
}
defaults!(AppearanceConfig {
    theme: Theme::System,
    accent: "#111111".into(),
    contrast: 0,
    density: Density::Comfortable,
    transparency: 70
});
defaults!(GeneralConfig {
    reminder_months: 3,
    launch_at_login: false
});
defaults!(OutputsConfig {
    follow_system_output: true,
    fallback: FallbackPolicy::System,
    priority: Vec::new(),
    return_when_reappears: false
});
defaults!(VolumeKeysConfig { enabled: true });
defaults!(RemoteConfig { enabled: false });
defaults!(AppsConfig {
    ducking: true,
    duck_level: 35,
    talk_apps: DEFAULT_TALK_APPS
        .iter()
        .map(|app| app.to_string())
        .collect(),
    pinned_apps: Vec::new(),
    hidden_apps: Vec::new(),
    excluded_apps: Vec::new()
});
defaults!(HudConfig { osd: true });
defaults!(WindowConfig {
    title_bar: TitleBarMode::Neutrafi,
    buttons: WindowButtons::Auto
});
defaults!(UserConfig {
    version: CONFIG_VERSION,
    appearance: AppearanceConfig::default(),
    general: GeneralConfig::default(),
    outputs: OutputsConfig::default(),
    volume_keys: VolumeKeysConfig::default(),
    remote: RemoteConfig::default(),
    apps: AppsConfig::default(),
    hud: HudConfig::default(),
    window: WindowConfig::default(),
    diagnostics: DiagnosticsConfig::default(),
    shortcuts: ShortcutsConfig::default(),
});
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct ConfigProblem {
    pub code: String,
    pub message: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub line: Option<usize>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub key: Option<String>,
}
impl ConfigProblem {
    fn new(code: &str, message: impl Into<String>) -> Self {
        Self {
            code: code.to_string(),
            message: message.into(),
            ..Self::default()
        }
    }
    fn at(
        code: &str,
        key: impl Into<String>,
        line: Option<usize>,
        message: impl Into<String>,
    ) -> Self {
        Self {
            code: code.to_string(),
            message: message.into(),
            line,
            key: Some(key.into()),
        }
    }
}
impl From<ConfigProblem> for CommandError {
    fn from(problem: ConfigProblem) -> Self {
        CommandError {
            code: problem.code,
            message: problem.message,
            line: problem.line,
        }
    }
}
#[derive(Clone, Debug, Serialize)]
pub struct ConfigSnapshot {
    pub config: UserConfig,
    pub path: String,
    pub error: Option<ConfigProblem>,
    pub warnings: Vec<ConfigProblem>,
}
#[derive(Clone)]
pub struct ConfigManager {
    inner: Arc<Mutex<Inner>>,
}
struct Inner {
    path: PathBuf,
    target: PathBuf,
    config: UserConfig,
    error: Option<ConfigProblem>,
    warnings: Vec<ConfigProblem>,
    last_content: Option<String>,
}
impl Inner {
    fn snapshot(&self) -> ConfigSnapshot {
        ConfigSnapshot {
            config: self.config.clone(),
            path: self.path.display().to_string(),
            error: self.error.clone(),
            warnings: self.warnings.clone(),
        }
    }
}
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
struct StartupConfig {
    diagnostics: DiagnosticsConfig,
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
fn resolve_target(path: &Path) -> PathBuf {
    let mut current = path.to_path_buf();
    for _ in 0..16 {
        match fs::symlink_metadata(&current) {
            Ok(meta) if meta.file_type().is_symlink() => match fs::read_link(&current) {
                Ok(link) => {
                    current = if link.is_absolute() {
                        link
                    } else {
                        current
                            .parent()
                            .unwrap_or_else(|| Path::new("."))
                            .join(link)
                    }
                }
                Err(_) => break,
            },
            _ => break,
        }
    }
    current
}
static TEMP_COUNTER: AtomicU64 = AtomicU64::new(0);
fn write_atomic(target: &Path, text: &str) -> std::io::Result<()> {
    if let Some(parent) = target.parent() {
        fs::create_dir_all(parent)?;
    }
    let name = target
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or("config.toml");
    let temporary = target.with_file_name(format!(
        ".{name}.tmp-{}-{}",
        std::process::id(),
        TEMP_COUNTER.fetch_add(1, Ordering::Relaxed)
    ));
    let permissions = fs::metadata(target).ok().map(|meta| meta.permissions());
    let result = (|| {
        let mut file = fs::File::create(&temporary)?;
        file.write_all(text.as_bytes())?;
        if let Some(permissions) = permissions {
            fs::set_permissions(&temporary, permissions)?;
        }
        // Without this a power cut can leave an empty file behind the rename.
        file.sync_all()?;
        drop(file);
        rename_replace(&temporary, target)
    })();
    if result.is_err() {
        let _ = fs::remove_file(&temporary);
    }
    result
}
fn rename_replace(from: &Path, to: &Path) -> std::io::Result<()> {
    #[cfg(windows)]
    {
        let mut result = fs::rename(from, to);
        for _ in 0..4 {
            if result.is_ok() {
                return result;
            }
            std::thread::sleep(Duration::from_millis(20));
            result = fs::rename(from, to);
        }
        result
    }
    #[cfg(not(windows))]
    {
        fs::rename(from, to)
    }
}
fn ser_error(error: toml_edit::ser::Error) -> ConfigProblem {
    ConfigProblem::new("config.invalid", error.to_string())
}
fn io_error(path: &Path, what: &str, error: impl fmt::Display) -> ConfigProblem {
    ConfigProblem::new(
        "io",
        format!("Could not {what} config file {}: {error}", path.display()),
    )
}
fn watch_error(detail: impl fmt::Display) -> ConfigProblem {
    ConfigProblem::new("config.watch", detail.to_string())
}
fn line_at(text: &str, offset: usize) -> usize {
    text.as_bytes()[..offset.min(text.len())]
        .iter()
        .filter(|byte| **byte == b'\n')
        .count()
        + 1
}
fn error_key(
    document: &toml_edit::Document<String>,
    span: Option<&std::ops::Range<usize>>,
) -> Option<String> {
    let rendered = toml_edit::de::from_document::<UserConfig>(document.clone().into_mut())
        .err()?
        .to_string();
    let mut key = rendered
        .rsplit_once("in `")?
        .1
        .trim()
        .trim_end_matches('`')
        .to_string();
    if let Some(span) = span {
        for (table, list) in [
            ("apps", "excluded_apps"),
            ("apps", "pinned_apps"),
            ("apps", "hidden_apps"),
            ("outputs", "priority"),
        ] {
            if !key.contains(&format!(".{list}.")) {
                continue;
            }
            let entries = document
                .as_table()
                .get(table)
                .and_then(Item::as_table_like)
                .and_then(|table| table.get(list));
            let inside = |range: Option<std::ops::Range<usize>>| {
                range.is_some_and(|range| range.start <= span.start && span.start <= range.end)
            };
            let index = match entries {
                Some(Item::Value(Value::Array(a))) => a.iter().position(|v| inside(v.span())),
                Some(Item::ArrayOfTables(a)) => a.iter().position(|t| inside(t.span())),
                _ => None,
            };
            if let Some(index) = index {
                key = key.replacen(&format!(".{list}."), &format!(".{list}[{index}]."), 1);
                break;
            }
        }
    }
    Some(key)
}
fn format_problem(
    code: &str,
    text: &str,
    message: &str,
    span: Option<std::ops::Range<usize>>,
    key: Option<String>,
) -> ConfigProblem {
    let line = span.as_ref().map(|range| line_at(text, range.start));
    let message = message.trim().trim_end_matches('.');
    let labelled = match line {
        Some(line) => {
            let snippet = text.lines().nth(line - 1).unwrap_or("").trim();
            if snippet.is_empty() {
                format!("Line {line}: {message}.")
            } else {
                format!("Line {line}, `{snippet}`: {message}.")
            }
        }
        None => format!("{message}."),
    };
    ConfigProblem {
        code: code.to_string(),
        message: labelled,
        line,
        key,
    }
}
fn validate_shortcuts_document(
    document: &toml_edit::Document<String>,
    text: &str,
) -> Result<(), ConfigProblem> {
    let Some(shortcuts) = document
        .as_table()
        .get("shortcuts")
        .and_then(Item::as_table_like)
    else {
        return Ok(());
    };
    let mut seen = BTreeMap::new();
    for (raw_key, item) in shortcuts.iter() {
        let Some(command) = item.as_str() else {
            continue;
        };
        let span = shortcuts
            .get_key_value(raw_key)
            .and_then(|(key, _)| key.span().or_else(|| item.span()));
        let problem = |message: String| {
            format_problem(
                "config.invalid",
                text,
                &message,
                span.clone(),
                Some(format!("shortcuts.{raw_key}")),
            )
        };
        let canonical = crate::shortcuts::parse_key(raw_key)
            .map_err(|error| problem(format!("`{raw_key}` is not a shortcut key: {error}")))?
            .canonical();
        if let Some(previous) = seen.get(&canonical) {
            return Err(problem(format!(
                "`{raw_key}` and `{previous}` set the same shortcut `{canonical}`"
            )));
        }
        seen.insert(canonical, raw_key.to_string());
        crate::shortcuts::validate_entry(raw_key, command)
            .map_err(|error| problem(format!("`{command}` is not a shortcut action: {error}")))?;
    }
    Ok(())
}
fn parse_config(
    text: &str,
) -> Result<(UserConfig, DocumentMut, Vec<ConfigProblem>), ConfigProblem> {
    let document = text
        .parse::<toml_edit::Document<String>>()
        .map_err(|error| {
            format_problem(
                "config.syntax",
                text,
                &error.message().replace('\n', " "),
                error.span(),
                None,
            )
        })?;
    validate_shortcuts_document(&document, text)?;
    let config: UserConfig = toml_edit::de::from_document(document.clone()).map_err(|error| {
        let message = error.message();
        let code = if message.starts_with("invalid type") {
            "config.type"
        } else {
            "config.invalid"
        };
        let span = error.span();
        format_problem(
            code,
            text,
            message,
            span.clone(),
            error_key(&document, span.as_ref()),
        )
    })?;
    let mut schema = UserConfig::default();
    // One sample entry gives each list its keys when the list is empty.
    schema.apps.excluded_apps.push(ExcludedApp::default());
    schema.apps.pinned_apps.push(ExcludedApp::default());
    schema.apps.hidden_apps.push(ExcludedApp::default());
    schema.outputs.priority.push(PriorityOutput {
        name: String::new(),
        id: Some(String::new()),
    });
    let schema = toml_edit::ser::to_document(&schema).map_err(ser_error)?;
    let mut warnings = Vec::new();
    warn_table(
        document.as_table(),
        schema.as_table(),
        text,
        "",
        &mut warnings,
    );
    Ok((config, document.into_mut(), warnings))
}
fn warn_table(
    user: &dyn TableLike,
    schema: &dyn TableLike,
    text: &str,
    prefix: &str,
    warnings: &mut Vec<ConfigProblem>,
) {
    for (key, item) in user.iter() {
        let full = if prefix.is_empty() {
            key.to_string()
        } else {
            format!("{prefix}.{key}")
        };
        let line = user
            .get_key_value(key)
            .and_then(|(key, _)| key.span().or_else(|| item.span()))
            .map(|span| line_at(text, span.start));
        if prefix.is_empty() && key == "shortcuts" {
            continue;
        }
        match schema.get(key) {
            Some(schema_item) => warn_item(item, schema_item, text, &full, warnings),
            None => warnings.push(ConfigProblem::at(
                "config.unknown",
                full.clone(),
                line,
                format!("Unknown key `{full}` is kept but not used."),
            )),
        }
    }
}
fn warn_item(
    item: &Item,
    schema: &Item,
    text: &str,
    prefix: &str,
    warnings: &mut Vec<ConfigProblem>,
) {
    if let (Some(user_table), Some(schema_table)) = (item.as_table_like(), schema.as_table_like()) {
        warn_table(user_table, schema_table, text, prefix, warnings);
        return;
    }
    let schema_entry = match schema {
        Item::Value(Value::Array(a)) => a
            .get(0)
            .and_then(Value::as_inline_table)
            .map(|t| t as &dyn TableLike),
        Item::ArrayOfTables(a) => a.get(0).map(|t| t as &dyn TableLike),
        _ => None,
    };
    let Some(schema_entry) = schema_entry else {
        return;
    };
    let entries: Vec<&dyn TableLike> = match item {
        Item::Value(Value::Array(a)) => a
            .iter()
            .filter_map(Value::as_inline_table)
            .map(|t| t as &dyn TableLike)
            .collect(),
        Item::ArrayOfTables(a) => a.iter().map(|t| t as &dyn TableLike).collect(),
        _ => Vec::new(),
    };
    for (index, entry) in entries.into_iter().enumerate() {
        warn_table(
            entry,
            schema_entry,
            text,
            &format!("{prefix}[{index}]"),
            warnings,
        );
    }
}
fn replace_item(user: &mut Item, new_item: &Item) {
    if let (Some(old_value), Some(new_value)) = (user.as_value(), new_item.as_value()) {
        let decor = old_value.decor().clone();
        let mut value = new_value.clone();
        *value.decor_mut() = decor;
        *user = Item::Value(value);
    } else {
        *user = new_item.clone();
    }
}
fn diff_array(user: &mut Item, old: &Item, new: &Item) -> bool {
    let (Some(old_array), Some(new_array)) = (
        old.as_value().and_then(Value::as_array),
        new.as_value().and_then(Value::as_array),
    ) else {
        return false;
    };
    if old_array.len() != new_array.len()
        || !old_array.iter().all(Value::is_inline_table)
        || !new_array.iter().all(Value::is_inline_table)
    {
        return false;
    }
    let old_entries: Vec<_> = old_array
        .iter()
        .filter_map(Value::as_inline_table)
        .collect();
    let new_entries: Vec<_> = new_array
        .iter()
        .filter_map(Value::as_inline_table)
        .collect();
    match user {
        Item::ArrayOfTables(tables) if tables.len() == old_entries.len() => {
            for index in 0..tables.len() {
                if let Some(table) = tables.get_mut(index) {
                    diff_table(table, old_entries[index], new_entries[index]);
                }
            }
            true
        }
        Item::Value(Value::Array(array))
            if array.len() == old_entries.len() && array.iter().all(Value::is_inline_table) =>
        {
            for index in 0..array.len() {
                if let Some(table) = array.get_mut(index).and_then(Value::as_inline_table_mut) {
                    diff_table(table, old_entries[index], new_entries[index]);
                }
            }
            true
        }
        _ => false,
    }
}
fn diff_table(user: &mut dyn TableLike, old: &dyn TableLike, new: &dyn TableLike) {
    for (key, new_item) in new.iter() {
        let Some(old_item) = old.get(key) else {
            continue;
        };
        if let Some(user_item) = user.get_mut(key) {
            if let (Some(old_table), Some(new_table)) =
                (old_item.as_table_like(), new_item.as_table_like())
            {
                if let Some(user_table) = user_item.as_table_like_mut() {
                    diff_table(user_table, old_table, new_table);
                    continue;
                }
            }
            // shortcut: a list that adds or removes entries is replaced whole,
            // dropping unknown keys in kept entries; merge by identity later.
            if !diff_array(user_item, old_item, new_item)
                && old_item.to_string() != new_item.to_string()
            {
                replace_item(user_item, new_item);
            }
        } else if old_item.to_string() != new_item.to_string() {
            let item = new_item
                .as_inline_table()
                .map(|table| Item::Table(table.clone().into_table()))
                .unwrap_or_else(|| new_item.clone());
            user.insert(key, item);
        }
    }
}
fn diff_shortcuts(
    user: &mut DocumentMut,
    old: &UserConfig,
    new: &UserConfig,
    new_item: Option<Item>,
) {
    if old.shortcuts == new.shortcuts {
        return;
    }
    let new_table = new_item.as_ref().and_then(Item::as_table_like);
    let Some(shortcuts_item) = user.as_table_mut().get_mut("shortcuts") else {
        if !new.shortcuts.0.is_empty() {
            let mut table = toml_edit::Table::new();
            for (canonical, value) in &new.shortcuts.0 {
                table.insert(canonical, Item::Value(Value::from(value.as_str())));
            }
            user.as_table_mut().insert("shortcuts", Item::Table(table));
        }
        return;
    };
    let Some(table) = shortcuts_item.as_table_like_mut() else {
        if let Some(item) = new_item {
            *shortcuts_item = item;
        }
        return;
    };
    let existing: Vec<(String, String)> = table
        .iter()
        .filter_map(|(doc_key, _)| {
            crate::shortcuts::parse_key(doc_key)
                .ok()
                .map(|combo| (combo.canonical(), doc_key.to_string()))
        })
        .collect();
    let mut kept_comments = String::new();
    for (canonical, doc_key) in &existing {
        if !new.shortcuts.0.contains_key(canonical) {
            if let Some((key, _)) = table.get_key_value(doc_key) {
                if let Some(prefix) = key.leaf_decor().prefix().and_then(|raw| raw.as_str()) {
                    for line in prefix.lines() {
                        if line.trim_start().starts_with('#') {
                            kept_comments.push_str(line);
                            kept_comments.push('\n');
                        }
                    }
                }
            }
            table.remove(doc_key);
        }
    }
    if !kept_comments.is_empty() {
        let first = table.iter().next().map(|(key, _)| key.to_string());
        if let Some(first) = first {
            if let Some(mut key) = table.key_mut(&first) {
                let old = key
                    .leaf_decor()
                    .prefix()
                    .and_then(|raw| raw.as_str())
                    .unwrap_or("")
                    .to_string();
                key.leaf_decor_mut()
                    .set_prefix(format!("{kept_comments}{old}"));
            }
        }
    }
    for (canonical, value) in &new.shortcuts.0 {
        let doc_key = existing
            .iter()
            .find(|(existing_canonical, _)| existing_canonical == canonical)
            .map(|(_, doc_key)| doc_key.clone());
        match doc_key {
            Some(doc_key) => {
                if let Some(user_item) = table.get_mut(&doc_key) {
                    replace_item(user_item, &Item::Value(Value::from(value.as_str())));
                }
            }
            None => {
                let item = new_table
                    .and_then(|new_table| new_table.get(canonical))
                    .cloned()
                    .unwrap_or(Item::Value(Value::from(value.as_str())));
                table.insert(canonical, item);
            }
        }
    }
}
fn apply_diff(
    user: &mut DocumentMut,
    old: &UserConfig,
    new: &UserConfig,
) -> Result<(), ConfigProblem> {
    let to_doc = |config: &UserConfig| toml_edit::ser::to_document(config).map_err(ser_error);
    let (old_doc, mut new_doc) = (to_doc(old)?, to_doc(new)?);
    let new_shortcuts = new_doc.as_table_mut().remove("shortcuts");
    diff_table(user.as_table_mut(), old_doc.as_table(), new_doc.as_table());
    diff_shortcuts(user, old, new, new_shortcuts);
    Ok(())
}
fn parse_config_json(value: serde_json::Value) -> Result<UserConfig, ConfigProblem> {
    let document = toml_edit::ser::to_document(&value).map_err(ser_error)?;
    toml_edit::de::from_document(document).map_err(|error| {
        let rendered = error.to_string();
        let (message, key) = rendered
            .split_once("\nin `")
            .map(|(message, key)| (message.trim(), key.trim_end_matches('`')))
            .unwrap_or((error.message(), ""));
        if key.is_empty() {
            ConfigProblem::new("config.invalid", message)
        } else {
            ConfigProblem::at("config.invalid", key, None, format!("`{key}` {message}"))
        }
    })
}
fn read_disk(inner: &Inner) -> Result<(Option<String>, DocumentMut, UserConfig), ConfigProblem> {
    match fs::read_to_string(&inner.target) {
        Ok(text) => match parse_config(&text) {
            Ok((config, document, _)) => Ok((Some(text), document, config)),
            Err(error) => Err(invalid_file(&inner.path, &error)),
        },
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            let (config, document, _) = parse_config(TEMPLATE)?;
            Ok((None, document, config))
        }
        Err(error) => Err(io_error(&inner.path, "read", error)),
    }
}
fn invalid_file(path: &Path, error: &ConfigProblem) -> ConfigProblem {
    ConfigProblem {
        code: "config.invalid".to_string(),
        message: format!(
            "Config file {}: {}. Fix it before changing settings; nothing was changed.",
            path.display(),
            error.message.trim_end_matches('.')
        ),
        line: error.line,
        key: error.key.clone(),
    }
}
impl ConfigManager {
    fn lock(&self) -> MutexGuard<'_, Inner> {
        self.inner
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }
    pub fn snapshot(&self) -> ConfigSnapshot {
        self.lock().snapshot()
    }
    pub fn config(&self) -> UserConfig {
        self.lock().config.clone()
    }
    pub fn open(path: PathBuf) -> Self {
        let target = resolve_target(&path);
        let mut inner = Inner {
            path,
            target,
            config: UserConfig::default(),
            error: None,
            warnings: Vec::new(),
            last_content: None,
        };
        match fs::read_to_string(&inner.target) {
            Ok(text) => {
                inner.last_content = Some(text.clone());
                match parse_config(&text) {
                    Ok((config, _, warnings)) => {
                        inner.config = config;
                        inner.warnings = warnings;
                    }
                    Err(error) => inner.error = Some(error),
                }
            }
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                let (config, _, warnings) = parse_config(TEMPLATE)
                    .unwrap_or_else(|_| (UserConfig::default(), DocumentMut::new(), Vec::new()));
                inner.config = config;
                inner.warnings = warnings;
                match write_atomic(&inner.target, TEMPLATE) {
                    Ok(()) => inner.last_content = Some(TEMPLATE.to_string()),
                    Err(error) => inner.error = Some(io_error(&inner.path, "create", error)),
                }
            }
            Err(error) => inner.error = Some(io_error(&inner.path, "read", error)),
        }
        Self {
            inner: Arc::new(Mutex::new(inner)),
        }
    }
    fn finish_save(
        inner: &mut Inner,
        document: DocumentMut,
        disk_text: Option<&str>,
    ) -> Result<ConfigSnapshot, ConfigProblem> {
        let text = document.to_string();
        if disk_text != Some(text.as_str()) {
            write_atomic(&inner.target, &text)
                .map_err(|error| io_error(&inner.path, "save", error))?;
        }
        let (config, _, warnings) = parse_config(&text)?;
        inner.config = config;
        inner.error = None;
        inner.warnings = warnings;
        inner.last_content = Some(text);
        Ok(inner.snapshot())
    }
    pub fn set_section<T: Serialize>(
        &self,
        section: &str,
        value: &T,
    ) -> Result<ConfigSnapshot, ConfigProblem> {
        let patch = serde_json::to_value(value)
            .map_err(|error| ConfigProblem::new("config.invalid", error.to_string()))?;
        let mut inner = self.lock();
        let (disk_text, mut document, disk_config) = read_disk(&inner)?;
        let mut merged = serde_json::to_value(&disk_config)
            .map_err(|error| ConfigProblem::new("config.invalid", error.to_string()))?;
        let known = serde_json::to_value(&inner.config)
            .map_err(|error| ConfigProblem::new("config.invalid", error.to_string()))?;
        let Some(target_section) = merged
            .get_mut(section)
            .and_then(serde_json::Value::as_object_mut)
        else {
            return Err(ConfigProblem::at(
                "config.unknown_section",
                section,
                None,
                format!("Unknown config section `{section}`."),
            ));
        };
        let Some(patch) = patch.as_object() else {
            return Err(ConfigProblem::at(
                "config.invalid",
                section,
                None,
                format!("`{section}` must be a table of settings."),
            ));
        };
        // Callers send whole sections. A value they left as last loaded must not
        // undo a hand edit the watcher has not reported yet. Shortcuts replace
        // their whole map, because a missing key means the user removed it; a
        // key added by hand on disk and not loaded yet is kept.
        if section == "shortcuts" {
            let known_section = known[section].as_object().cloned().unwrap_or_default();
            target_section
                .retain(|key, _| patch.contains_key(key) || !known_section.contains_key(key));
            for (key, value) in patch {
                if known_section.get(key) == Some(value) {
                    continue;
                }
                target_section.insert(key.clone(), value.clone());
            }
        } else {
            for (key, value) in patch
                .iter()
                .filter(|(key, value)| known[section].get(key) != Some(value))
            {
                target_section.insert(key.clone(), value.clone());
            }
        }
        let target = parse_config_json(merged)?;
        apply_diff(&mut document, &disk_config, &target)?;
        Self::finish_save(&mut inner, document, disk_text.as_deref())
    }
    fn reload_external(&self) -> Option<ConfigSnapshot> {
        let mut inner = self.lock();
        let text = match fs::read_to_string(&inner.target) {
            Ok(text) => text,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                let config = UserConfig::default();
                let changed =
                    inner.config != config || inner.error.is_some() || !inner.warnings.is_empty();
                inner.config = config;
                inner.error = None;
                inner.warnings = Vec::new();
                inner.last_content = None;
                return changed.then(|| inner.snapshot());
            }
            Err(error) => {
                let problem = io_error(&inner.path, "read", error);
                let changed = inner.error.as_ref() != Some(&problem);
                inner.error = Some(problem);
                return changed.then(|| inner.snapshot());
            }
        };
        // An in-place save truncates before it writes; an empty read is that save
        // in progress, so wait for the next file event instead of loading defaults.
        if text.is_empty() {
            return None;
        }
        if inner.last_content.as_deref() == Some(text.as_str()) {
            return None;
        }
        inner.last_content = Some(text.clone());
        match parse_config(&text) {
            Ok((config, _, warnings)) => {
                let changed =
                    inner.config != config || inner.error.is_some() || inner.warnings != warnings;
                inner.config = config;
                inner.error = None;
                inner.warnings = warnings;
                changed.then(|| inner.snapshot())
            }
            Err(problem) => {
                let changed = inner.error.as_ref() != Some(&problem);
                inner.error = Some(problem);
                changed.then(|| inner.snapshot())
            }
        }
    }
    pub fn watch(
        &self,
        on_change: impl Fn(ConfigSnapshot) + Send + Sync + 'static,
    ) -> Result<(), ConfigProblem> {
        let target = self.lock().target.clone();
        let folder = target
            .parent()
            .filter(|parent| !parent.as_os_str().is_empty())
            .unwrap_or_else(|| Path::new("."))
            .to_path_buf();
        let manager = self.clone();
        let callback = Arc::new(on_change);
        let (sender, receiver) = std::sync::mpsc::channel();
        let mut watcher = notify::recommended_watcher(move |event| {
            let _ = sender.send(event);
        })
        .map_err(|error| watch_error(format!("Could not watch config folder: {error}")))?;
        watcher
            .watch(&folder, RecursiveMode::NonRecursive)
            .map_err(|error| {
                watch_error(format!(
                    "Could not watch config folder {}: {error}",
                    folder.display()
                ))
            })?;
        std::thread::Builder::new()
            .name("neutrafi-config-watch".into())
            .spawn(move || {
                let _watcher = watcher;
                while receiver.recv().is_ok() {
                    std::thread::sleep(Duration::from_millis(120));
                    while receiver.try_recv().is_ok() {}
                    if let Some(snapshot) = manager.reload_external() {
                        callback(snapshot);
                    }
                }
            })
            .map_err(|error| watch_error(format!("Could not start config watcher: {error}")))?;
        Ok(())
    }
    fn ensure_file(&self) -> Result<PathBuf, ConfigProblem> {
        let inner = self.lock();
        let exists = fs::symlink_metadata(&inner.path)
            .map(|meta| meta.is_file() || meta.file_type().is_symlink())
            .unwrap_or(false);
        if !exists {
            write_atomic(&inner.target, TEMPLATE)
                .map_err(|error| io_error(&inner.path, "create", error))?;
        }
        Ok(inner.path.clone())
    }
}
pub fn manager(app: &AppHandle) -> ConfigManager {
    app.state::<ConfigManager>().inner().clone()
}
pub fn apply_live(app: &AppHandle, config: &UserConfig) {
    crate::media_keys::apply_config(app, config.volume_keys.enabled);
    crate::device_commands::apply_apps_config(app, &config.apps);
    crate::shortcuts::apply_config(app, &config.shortcuts);
    crate::launch_at_login::apply_config(app, config.general.launch_at_login);
    crate::osd::set_enabled(config.hud.osd);
    crate::remote_commands::apply_config(app, config.remote.enabled);
    crate::window_chrome::apply(app, &config.window);
    crate::output_fallback::follow_system_changed(config.outputs.follow_system_output);
}
pub fn publish_apps(app: &AppHandle, snapshot: &ConfigSnapshot) {
    if snapshot.error.is_none() {
        crate::device_commands::apply_apps_config(app, &snapshot.config.apps);
    }
    let _ = app.emit(CONFIG_EVENT, snapshot);
}
fn publish_saved(app: &AppHandle, section: &str, snapshot: &ConfigSnapshot) {
    if snapshot.error.is_none() {
        match section {
            "volume_keys" => {
                crate::media_keys::apply_config(app, snapshot.config.volume_keys.enabled)
            }
            "apps" => crate::device_commands::apply_apps_config(app, &snapshot.config.apps),
            "shortcuts" => crate::shortcuts::apply_config(app, &snapshot.config.shortcuts),
            "general" => {
                crate::launch_at_login::apply_config(app, snapshot.config.general.launch_at_login)
            }
            "hud" => crate::osd::set_enabled(snapshot.config.hud.osd),
            "window" => crate::window_chrome::apply(app, &snapshot.config.window),
            _ => {}
        }
    }
    let _ = app.emit(CONFIG_EVENT, snapshot);
}
pub fn save_section<T: Serialize>(
    app: &AppHandle,
    section: &str,
    value: &T,
) -> Result<ConfigSnapshot, CommandError> {
    let snapshot = manager(app).set_section(section, value)?;
    publish_saved(app, section, &snapshot);
    Ok(snapshot)
}
/// Install the manager at startup, create the file when missing and start the
/// folder watcher. A watcher failure is reported but never stops the app.
pub fn install(app: &AppHandle) -> ConfigManager {
    let manager = ConfigManager::open(config_path());
    let watch_app = app.clone();
    if let Err(error) = manager.watch(move |snapshot| {
        let _ = watch_app.emit(CONFIG_EVENT, &snapshot);
        match &snapshot.error {
            None => apply_live(&watch_app, &snapshot.config),
            Some(error) => log_problem(&snapshot.path, error),
        }
    }) {
        tracing::warn!("Neutrafi config watcher is unavailable: {}", error.message);
    }
    let snapshot = manager.snapshot();
    if let Some(error) = &snapshot.error {
        log_problem(&snapshot.path, error);
    }
    manager
}
fn log_problem(path: &str, error: &ConfigProblem) {
    tracing::warn!("Neutrafi config {path}: {}", error.message);
}
#[tauri::command]
pub fn config_get(manager: State<'_, ConfigManager>) -> ConfigSnapshot {
    manager.snapshot()
}
#[tauri::command]
pub fn config_set_section(
    app: AppHandle,
    section: String,
    value: serde_json::Value,
) -> Result<ConfigSnapshot, CommandError> {
    save_section(&app, &section, &value)
}
#[tauri::command]
pub fn config_open(manager: State<'_, ConfigManager>) -> Result<(), CommandError> {
    let path = manager.inner().ensure_file().map_err(CommandError::from)?;
    crate::host_commands::open_target(&path.display().to_string())
}

#[cfg(test)]
mod tests {
    #[test]
    fn startup_diagnostics_reads_log_level_and_reports_bad_values() {
        let dir = std::env::temp_dir().join(format!("neutrafi-startup-{}", std::process::id()));
        fs::create_dir_all(&dir).expect("create test dir");
        let path = dir.join("config.toml");
        fs::write(&path, "[diagnostics]\nlog_level = \"debug\"\n").expect("write");
        assert_eq!(
            startup_diagnostics(&path).expect("valid").log_level,
            LogLevel::Debug
        );
        fs::write(&path, "[diagnostics]\nlog_level = \"trace\"\n").expect("write");
        assert!(startup_diagnostics(&path).is_err());
        assert_eq!(
            startup_diagnostics(&dir.join("missing.toml")).expect("missing is fine"),
            DiagnosticsConfig::default()
        );
        let _ = fs::remove_dir_all(&dir);
    }

    use super::*;
    use std::sync::mpsc;

    static COUNTER: AtomicU64 = AtomicU64::new(0);

    struct TempDir {
        path: PathBuf,
    }

    impl TempDir {
        fn new() -> Self {
            let unique = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .expect("clock")
                .as_nanos();
            let sequence = COUNTER.fetch_add(1, Ordering::Relaxed);
            let path = std::env::temp_dir().join(format!(
                "nf-config-{}-{unique}-{sequence}",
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

    #[test]
    fn path_uses_absolute_xdg_then_home_and_env_override() {
        let env = |values: &[(&str, &str)]| {
            let values: Vec<(String, String)> = values
                .iter()
                .map(|(key, value)| (key.to_string(), value.to_string()))
                .collect();
            move |key: &str| {
                values
                    .iter()
                    .find(|(name, _)| name == key)
                    .map(|(_, value)| value.clone())
            }
        };
        #[cfg(not(windows))]
        {
            let xdg = config_path_from(&env(&[
                ("XDG_CONFIG_HOME", "/tmp/cfg"),
                ("HOME", "/home/tester"),
            ]));
            assert_eq!(xdg, PathBuf::from("/tmp/cfg/neutrafi/config.toml"));
            // Bug 5: relative XDG_CONFIG_HOME is ignored per the XDG spec.
            let relative = config_path_from(&env(&[
                ("XDG_CONFIG_HOME", "relative/cfg"),
                ("HOME", "/home/tester"),
            ]));
            assert_eq!(
                relative,
                PathBuf::from("/home/tester/.config/neutrafi/config.toml")
            );
            let home = config_path_from(&env(&[("HOME", "/home/tester")]));
            assert_eq!(
                home,
                PathBuf::from("/home/tester/.config/neutrafi/config.toml")
            );
        }
        #[cfg(windows)]
        {
            let appdata =
                config_path_from(&env(&[("APPDATA", r"C:\Users\tester\AppData\Roaming")]));
            assert_eq!(
                appdata,
                PathBuf::from(r"C:\Users\tester\AppData\Roaming")
                    .join("neutrafi")
                    .join("config.toml")
            );
        }
        let override_path = config_path_from(&env(&[("NEUTRAFI_CONFIG", "/tmp/custom.toml")]));
        assert_eq!(override_path, PathBuf::from("/tmp/custom.toml"));
    }

    #[test]
    fn missing_file_gets_defaults_and_a_commented_template() {
        let temp = TempDir::new();
        let path = temp.path.join("neutrafi").join("config.toml");
        let manager = ConfigManager::open(path.clone());
        let snapshot = manager.snapshot();
        assert_eq!(snapshot.config, UserConfig::default());
        assert!(snapshot.error.is_none());
        assert!(snapshot.warnings.is_empty());
        let text = fs::read_to_string(&path).expect("template created");
        assert!(text.contains("# Neutrafi user preferences"));
        assert!(text.contains("transparency = 70"));
    }

    #[test]
    fn missing_keys_mean_defaults() {
        let temp = TempDir::new();
        let path = temp.path.join("config.toml");
        fs::write(&path, "[appearance]\ntheme = \"dark\"\n").unwrap();
        let snapshot = ConfigManager::open(path).snapshot();
        assert!(snapshot.error.is_none());
        assert_eq!(snapshot.config.appearance.theme, Theme::Dark);
        assert_eq!(snapshot.config.appearance.transparency, 70);
        assert_eq!(snapshot.config.general.reminder_months, 3);
        assert!(snapshot.config.outputs.follow_system_output);
        assert!(snapshot.config.volume_keys.enabled);
        assert_eq!(snapshot.config.apps.duck_level, 35);
    }

    #[test]
    fn hud_osd_defaults_on_and_round_trips() {
        let temp = TempDir::new();
        let path = temp.path.join("config.toml");
        fs::write(&path, "version = 1\n[hud]\nosd = false\n").unwrap();
        let manager = ConfigManager::open(path.clone());
        assert!(!manager.config().hud.osd);
        manager
            .set_section("hud", &serde_json::json!({ "osd": true }))
            .expect("save");
        let saved = fs::read_to_string(&path).unwrap();
        assert!(saved.contains("[hud]\nosd = true"), "{saved}");
        assert!(ConfigManager::open(path).config().hud.osd);
        assert!(UserConfig::default().hud.osd);
    }

    #[test]
    fn window_section_defaults_round_trips_and_warns_on_bad_values() {
        let temp = TempDir::new();
        let path = temp.path.join("config.toml");
        fs::write(
            &path,
            "version = 1\n[window]\ntitle_bar = \"system\"\nbuttons = \"left\"\n",
        )
        .unwrap();
        let manager = ConfigManager::open(path.clone());
        let snapshot = manager.snapshot();
        assert!(snapshot.error.is_none(), "{:?}", snapshot.error);
        assert_eq!(snapshot.config.window.title_bar, TitleBarMode::System);
        assert_eq!(snapshot.config.window.buttons, WindowButtons::Left);

        let mut window = manager.config().window;
        window.title_bar = TitleBarMode::Neutrafi;
        window.buttons = WindowButtons::Right;
        manager.set_section("window", &window).expect("save");
        let saved = fs::read_to_string(&path).unwrap();
        assert!(saved.contains("[window]"));
        assert!(saved.contains("title_bar = \"neutrafi\""), "{saved}");
        assert!(saved.contains("buttons = \"right\""), "{saved}");
        let reloaded = ConfigManager::open(path.clone()).snapshot();
        assert_eq!(reloaded.config.window.title_bar, TitleBarMode::Neutrafi);
        assert_eq!(reloaded.config.window.buttons, WindowButtons::Right);

        for (text, key, needle) in [
            (
                "version = 1\n[window]\ntitle_bar = \"native\"\n",
                "window.title_bar",
                "neutrafi",
            ),
            (
                "version = 1\n[window]\nbuttons = \"middle\"\n",
                "window.buttons",
                "auto",
            ),
        ] {
            fs::write(&path, text).unwrap();
            let snapshot = ConfigManager::open(path.clone()).snapshot();
            let error = snapshot.error.expect("bad window value");
            assert_eq!(error.code, "config.invalid");
            assert_eq!(error.key.as_deref(), Some(key));
            assert_eq!(error.line, Some(3));
            assert!(error.message.contains(needle), "{}", error.message);
        }
    }

    #[test]
    fn remote_enabled_defaults_off_and_round_trips() {
        let temp = TempDir::new();
        let path = temp.path.join("config.toml");
        let manager = ConfigManager::open(path.clone());
        assert!(!manager.config().remote.enabled);
        let text = fs::read_to_string(&path).unwrap();
        assert!(
            text.contains(
                "[remote]\n# Start Remote with the app and reopen the local-network port.\nenabled = false"
            ),
            "{text}"
        );

        manager
            .set_section("remote", &RemoteConfig { enabled: true })
            .expect("save");
        let saved = fs::read_to_string(&path).unwrap();
        assert!(
            saved.contains(
                "[remote]\n# Start Remote with the app and reopen the local-network port.\nenabled = true"
            ),
            "{saved}"
        );
        let reloaded = ConfigManager::open(path).snapshot();
        assert!(reloaded.error.is_none(), "{:?}", reloaded.error);
        assert!(reloaded.config.remote.enabled);
    }

    #[test]
    fn round_trip_keeps_comments_key_order_and_unknown_keys() {
        let temp = TempDir::new();
        let path = temp.path.join("config.toml");
        let original = r#"# my header
version = 1
my_future_key = "keep me"

[appearance]
# pick a theme
theme = "dark" # trailing note
contrast = 10

[future_section]
answer = 42

[apps]
ducking = true
duck_level = 20
"#;
        fs::write(&path, original).unwrap();
        let manager = ConfigManager::open(path.clone());
        let snapshot = manager.snapshot();
        assert!(snapshot.error.is_none());
        assert_eq!(snapshot.warnings.len(), 2);
        assert!(snapshot
            .warnings
            .iter()
            .any(|warning| warning.key.as_deref() == Some("my_future_key")));
        assert!(snapshot
            .warnings
            .iter()
            .any(|warning| warning.key.as_deref() == Some("future_section")));

        let mut appearance = manager.config().appearance;
        appearance.theme = Theme::Light;
        manager
            .set_section("appearance", &appearance)
            .expect("save");
        let saved = fs::read_to_string(&path).unwrap();
        assert!(saved.contains("# my header"));
        assert!(saved.contains("# pick a theme"));
        assert!(saved.contains("# trailing note"));
        assert!(saved.contains("my_future_key = \"keep me\""));
        assert!(saved.contains("[future_section]\nanswer = 42"));
        assert!(saved.contains("theme = \"light\""));
        let theme_index = saved.find("theme =").unwrap();
        let contrast_index = saved.find("contrast =").unwrap();
        assert!(theme_index < contrast_index);
        let reloaded = ConfigManager::open(path).snapshot();
        assert_eq!(reloaded.config.appearance.theme, Theme::Light);
        assert_eq!(reloaded.config.apps.duck_level, 20);
    }

    #[test]
    fn saving_only_changes_changed_values() {
        let temp = TempDir::new();
        let path = temp.path.join("config.toml");
        fs::write(&path, "[appearance]\ntheme = \"light\"\ncontrast = 10\n").unwrap();
        let manager = ConfigManager::open(path.clone());
        let mut general = manager.config().general;
        general.reminder_months = 6;
        manager.set_section("general", &general).expect("save");
        let saved = fs::read_to_string(&path).unwrap();
        assert!(saved.contains("theme = \"light\""));
        assert!(saved.contains("contrast = 10"));
        assert!(saved.contains("[general]\nreminder_months = 6"));
        assert!(!saved.contains("transparency"));
    }

    #[test]
    fn save_rereads_disk_and_keeps_an_unseen_external_edit() {
        // Bug 1: edit the file without the watcher, then save another section.
        let temp = TempDir::new();
        let path = temp.path.join("config.toml");
        let manager = ConfigManager::open(path.clone());
        fs::write(
            &path,
            "version = 1\n[general]\nreminder_months = 6\n[appearance]\ncontrast = 12\n",
        )
        .unwrap();
        let mut appearance = manager.config().appearance;
        appearance.theme = Theme::Dark;
        manager
            .set_section("appearance", &appearance)
            .expect("save");
        let saved = fs::read_to_string(&path).unwrap();
        assert!(saved.contains("reminder_months = 6"));
        assert!(saved.contains("theme = \"dark\""));
        assert!(saved.contains("contrast = 12"), "same section: {saved}");
        assert_eq!(
            ConfigManager::open(path).config().general.reminder_months,
            6
        );
    }

    #[test]
    fn invalid_disk_edit_refuses_save_and_deleted_file_is_recreated() {
        let temp = TempDir::new();
        let path = temp.path.join("config.toml");
        let manager = ConfigManager::open(path.clone());
        let broken = "version = 1\n[appearance\n";
        fs::write(&path, broken).unwrap();
        let mut appearance = manager.config().appearance;
        appearance.theme = Theme::Dark;
        let error = manager
            .set_section("appearance", &appearance)
            .expect_err("refuses invalid disk file");
        assert_eq!(error.code, "config.invalid");
        assert_eq!(fs::read_to_string(&path).unwrap(), broken);
        fs::remove_file(&path).unwrap();
        manager
            .set_section("appearance", &appearance)
            .expect("recreate");
        let saved = fs::read_to_string(&path).unwrap();
        assert!(saved.contains("# Neutrafi user preferences"));
        assert!(saved.contains("theme = \"dark\""));
    }

    #[cfg(unix)]
    #[test]
    fn save_keeps_file_permissions() {
        // Bug 2: saving must keep 0600.
        use std::os::unix::fs::PermissionsExt;
        let temp = TempDir::new();
        let path = temp.path.join("config.toml");
        fs::write(&path, "version = 1\n").unwrap();
        fs::set_permissions(&path, fs::Permissions::from_mode(0o600)).unwrap();
        let manager = ConfigManager::open(path.clone());
        let mut general = manager.config().general;
        general.reminder_months = 6;
        manager.set_section("general", &general).expect("save");
        let mode = fs::metadata(&path).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode, 0o600);
    }

    #[test]
    fn inline_dotted_and_array_of_tables_load_and_save() {
        // Bug 3: inline tables, dotted keys and [[apps.excluded_apps]].
        let temp = TempDir::new();
        let path = temp.path.join("config.toml");
        fs::write(&path, "version = 1\nappearance = { theme = \"dark\" }\n").unwrap();
        let manager = ConfigManager::open(path.clone());
        assert_eq!(manager.config().appearance.theme, Theme::Dark);
        let mut appearance = manager.config().appearance;
        appearance.contrast = 42;
        manager
            .set_section("appearance", &appearance)
            .expect("inline save");
        let saved = fs::read_to_string(&path).unwrap();
        assert!(saved.contains("appearance = { theme = \"dark\""), "{saved}");
        let loaded = ConfigManager::open(path.clone()).snapshot();
        assert!(loaded.error.is_none());
        assert_eq!(loaded.config.appearance.theme, Theme::Dark);
        assert_eq!(loaded.config.appearance.contrast, 42);

        fs::write(
            &path,
            "version = 1\nappearance.theme = \"dark\"\nappearance.contrast = 10\n",
        )
        .unwrap();
        let manager = ConfigManager::open(path.clone());
        let mut appearance = manager.config().appearance;
        appearance.theme = Theme::Light;
        manager
            .set_section("appearance", &appearance)
            .expect("dotted save");
        let saved = fs::read_to_string(&path).unwrap();
        assert!(saved.contains("appearance.theme = \"light\""), "{saved}");
        assert!(saved.contains("appearance.contrast = 10"));
        let loaded = ConfigManager::open(path.clone()).snapshot();
        assert!(loaded.error.is_none());
        assert_eq!(loaded.config.appearance.theme, Theme::Light);

        fs::write(
            &path,
            "version = 1\n[[apps.excluded_apps]]\nname = \"REAPER\"\nidentifier = \"com.cockos.reaper\"\nkeep = \"yes\"\n",
        )
        .unwrap();
        let manager = ConfigManager::open(path.clone());
        let snapshot = manager.snapshot();
        assert!(snapshot.error.is_none());
        assert_eq!(snapshot.config.apps.excluded_apps.len(), 1);
        assert!(snapshot
            .warnings
            .iter()
            .any(|warning| warning.key.as_deref() == Some("apps.excluded_apps[0].keep")));
        let mut apps = manager.config().apps;
        apps.excluded_apps[0].name = "REAPER 7".to_string();
        manager.set_section("apps", &apps).expect("aot save");
        let saved = fs::read_to_string(&path).unwrap();
        assert!(saved.contains("[[apps.excluded_apps]]"), "{saved}");
        assert!(saved.contains("name = \"REAPER 7\""), "{saved}");
        assert!(saved.contains("keep = \"yes\""), "{saved}");
    }

    #[test]
    fn failed_replace_keeps_target_and_removes_temporary_file() {
        // Bug 4: failed rename leaves the old path and cleans the temp file.
        let temp = TempDir::new();
        let target = temp.path.join("config.toml");
        fs::create_dir(&target).unwrap();
        assert!(write_atomic(&target, "version = 1\n").is_err());
        assert!(target.is_dir());
        let leftovers: Vec<_> = fs::read_dir(&temp.path)
            .unwrap()
            .filter_map(Result::ok)
            .filter(|entry| entry.file_name().to_string_lossy().contains(".tmp-"))
            .collect();
        assert!(leftovers.is_empty());
    }

    #[test]
    fn partial_section_keeps_other_fields() {
        // Bug 6: a partial section merges over the disk section.
        let temp = TempDir::new();
        let path = temp.path.join("config.toml");
        fs::write(
            &path,
            "version = 1\n[appearance]\ntheme = \"light\"\naccent = \"#112233\"\ncontrast = 12\n",
        )
        .unwrap();
        let manager = ConfigManager::open(path.clone());
        manager
            .set_section("appearance", &serde_json::json!({ "theme": "dark" }))
            .expect("partial save");
        let saved = manager.snapshot();
        assert_eq!(saved.config.appearance.theme, Theme::Dark);
        assert_eq!(saved.config.appearance.accent, "#112233");
        assert_eq!(saved.config.appearance.contrast, 12);
        manager
            .set_section("general", &serde_json::json!({ "reminder_months": 6 }))
            .expect("partial general");
        assert_eq!(manager.config().general.reminder_months, 6);
    }

    #[cfg(unix)]
    #[test]
    fn symlink_is_kept_and_target_is_written() {
        use std::os::unix::fs::symlink;
        let temp = TempDir::new();
        let target = temp.path.join("dotfiles-config.toml");
        fs::write(
            &target,
            "# dotfile\nversion = 1\n[appearance]\ntheme = \"dark\"\n",
        )
        .unwrap();
        let link = temp.path.join("config.toml");
        symlink(&target, &link).expect("symlink");
        let manager = ConfigManager::open(link.clone());
        let mut appearance = manager.config().appearance;
        appearance.theme = Theme::Light;
        manager
            .set_section("appearance", &appearance)
            .expect("save");
        assert!(fs::symlink_metadata(&link)
            .unwrap()
            .file_type()
            .is_symlink());
        let saved = fs::read_to_string(&target).unwrap();
        assert!(saved.contains("# dotfile"));
        assert!(saved.contains("theme = \"light\""));
        assert_eq!(fs::read_link(&link).unwrap(), target);
    }

    #[test]
    fn an_empty_read_mid_save_keeps_the_current_settings() {
        let temp = TempDir::new();
        let path = temp.path.join("config.toml");
        fs::write(&path, "[appearance]\ntheme = \"dark\"\n").unwrap();
        let manager = ConfigManager::open(path.clone());

        fs::write(&path, "").unwrap();
        assert!(manager.reload_external().is_none());
        assert_eq!(manager.config().appearance.theme, Theme::Dark);

        fs::write(&path, "[appearance]\ntheme = \"light\"\n").unwrap();
        let snapshot = manager.reload_external().expect("finished save reported");
        assert_eq!(snapshot.config.appearance.theme, Theme::Light);
    }

    #[test]
    fn invalid_file_keeps_last_good_and_is_never_overwritten() {
        let temp = TempDir::new();
        let path = temp.path.join("config.toml");
        fs::write(&path, "[appearance]\ntheme = \"dark\"\n").unwrap();
        let manager = ConfigManager::open(path.clone());
        assert_eq!(manager.config().appearance.theme, Theme::Dark);

        let broken = "[appearance\ntheme = \"light\"\n";
        fs::write(&path, broken).unwrap();
        let snapshot = manager.reload_external().expect("problem reported");
        assert_eq!(snapshot.error.as_ref().unwrap().code, "config.syntax");
        assert!(snapshot.error.as_ref().unwrap().line.is_some());
        assert_eq!(manager.config().appearance.theme, Theme::Dark);

        let mut appearance = manager.config().appearance;
        appearance.theme = Theme::Light;
        let error = manager
            .set_section("appearance", &appearance)
            .expect_err("writes are refused while invalid");
        assert_eq!(error.code, "config.invalid");
        assert_eq!(fs::read_to_string(&path).unwrap(), broken);
    }

    #[test]
    fn range_error_reports_line_key_and_plain_message() {
        let temp = TempDir::new();
        let path = temp.path.join("config.toml");
        fs::write(
            &path,
            "version = 1\n[appearance]\ntheme = \"dark\"\ncontrast = 120\n",
        )
        .unwrap();
        let snapshot = ConfigManager::open(path).snapshot();
        let error = snapshot.error.expect("range error");
        assert_eq!(error.code, "config.invalid");
        assert_eq!(error.key.as_deref(), Some("appearance.contrast"));
        assert_eq!(error.line, Some(4));
        assert!(error.message.contains("Line 4, `contrast = 120`:"));
        assert!(error.message.contains("between 0 and 100"));
    }

    #[test]
    fn wrong_type_reports_line_and_key() {
        let temp = TempDir::new();
        let path = temp.path.join("config.toml");
        fs::write(&path, "[apps]\nduck_level = \"loud\"\n").unwrap();
        let snapshot = ConfigManager::open(path).snapshot();
        let error = snapshot.error.expect("type error");
        assert_eq!(error.code, "config.type");
        assert_eq!(error.key.as_deref(), Some("apps.duck_level"));
        assert_eq!(error.line, Some(2));
    }

    #[test]
    fn unknown_keys_warn_but_do_not_fail() {
        let temp = TempDir::new();
        let path = temp.path.join("config.toml");
        fs::write(&path, "[appearance]\ntheme = \"dark\"\nfuture = true\n").unwrap();
        let snapshot = ConfigManager::open(path).snapshot();
        assert!(snapshot.error.is_none());
        assert_eq!(snapshot.config.appearance.theme, Theme::Dark);
        assert_eq!(snapshot.warnings.len(), 1);
        assert_eq!(snapshot.warnings[0].code, "config.unknown");
        assert_eq!(
            snapshot.warnings[0].key.as_deref(),
            Some("appearance.future")
        );
        assert_eq!(snapshot.warnings[0].line, Some(3));
    }

    #[test]
    fn excluded_apps_round_trip_and_validate() {
        let temp = TempDir::new();
        let path = temp.path.join("config.toml");
        let manager = ConfigManager::open(path.clone());
        let mut apps = manager.config().apps;
        apps.excluded_apps.push(ExcludedApp {
            name: "REAPER".to_string(),
            identifier: "com.cockos.reaper".to_string(),
        });
        manager.set_section("apps", &apps).expect("save");
        let reloaded = ConfigManager::open(path.clone()).snapshot();
        assert_eq!(
            reloaded.config.apps.excluded_apps,
            vec![ExcludedApp {
                name: "REAPER".to_string(),
                identifier: "com.cockos.reaper".to_string(),
            }]
        );
        assert!(fs::read_to_string(&path)
            .unwrap()
            .contains("name = \"REAPER\""));

        fs::write(
            &path,
            "[[apps.excluded_apps]]\nname = \"REAPER\"\nidentifier = \"com.cockos.reaper\"\n",
        )
        .unwrap();
        let array_of_tables = ConfigManager::open(path.clone()).snapshot();
        assert!(array_of_tables.error.is_none());
        assert_eq!(array_of_tables.config.apps.excluded_apps.len(), 1);

        fs::write(
            &path,
            "[apps]\nexcluded_apps = [{ name = \"Bad\", identifier = \" leading\" }]\n",
        )
        .unwrap();
        let error = ConfigManager::open(path)
            .snapshot()
            .error
            .expect("invalid identifier");
        assert_eq!(
            error.key.as_deref(),
            Some("apps.excluded_apps[0].identifier")
        );
    }

    #[test]
    fn priority_round_trip_and_validate() {
        let temp = TempDir::new();
        let path = temp.path.join("config.toml");
        let manager = ConfigManager::open(path.clone());
        let mut outputs = manager.config().outputs;
        outputs.fallback = FallbackPolicy::Priority;
        outputs.priority.push(PriorityOutput {
            name: "Desk Speakers".to_string(),
            id: Some("dev-desk".to_string()),
        });
        outputs.priority.push(PriorityOutput {
            name: "Built-in".to_string(),
            id: None,
        });
        manager.set_section("outputs", &outputs).expect("save");
        let saved = fs::read_to_string(&path).unwrap();
        assert!(saved.contains("name = \"Desk Speakers\""), "{saved}");
        assert!(saved.contains("id = \"dev-desk\""), "{saved}");
        let reloaded = ConfigManager::open(path.clone()).snapshot();
        assert_eq!(reloaded.config.outputs.fallback, FallbackPolicy::Priority);
        assert_eq!(
            reloaded.config.outputs.priority,
            vec![
                PriorityOutput {
                    name: "Desk Speakers".to_string(),
                    id: Some("dev-desk".to_string()),
                },
                PriorityOutput {
                    name: "Built-in".to_string(),
                    id: None,
                },
            ]
        );

        fs::write(
            &path,
            "[outputs]\npriority = [{ name = \"Desk Speakers\" }, { name = \"HDMI\", id = \"out-hdmi\" }]\n",
        )
        .unwrap();
        let inline = ConfigManager::open(path.clone()).snapshot();
        assert!(inline.error.is_none());
        assert_eq!(inline.config.outputs.priority.len(), 2);
        assert_eq!(inline.config.outputs.priority[0].id, None);
        assert_eq!(
            inline.config.outputs.priority[1].id.as_deref(),
            Some("out-hdmi")
        );
        assert!(inline.warnings.is_empty(), "{:?}", inline.warnings);

        fs::write(
            &path,
            "[[outputs.priority]]\nname = \"Desk Speakers\"\nid = \"dev-desk\"\n",
        )
        .unwrap();
        let manager = ConfigManager::open(path.clone());
        let mut outputs = manager.config().outputs;
        outputs.priority[0].name = "Desk Speakers 2".to_string();
        manager.set_section("outputs", &outputs).expect("aot save");
        let saved = fs::read_to_string(&path).unwrap();
        assert!(saved.contains("[[outputs.priority]]"), "{saved}");
        assert!(saved.contains("name = \"Desk Speakers 2\""), "{saved}");

        fs::write(&path, "[[outputs.priority]]\nname = \"  \"\n").unwrap();
        let error = ConfigManager::open(path.clone())
            .snapshot()
            .error
            .expect("invalid name");
        assert_eq!(error.key.as_deref(), Some("outputs.priority.name"));

        fs::write(
            &path,
            "[outputs]\npriority = [{ name = \"Desk\", id = \"\" }]\n",
        )
        .unwrap();
        let error = ConfigManager::open(path)
            .snapshot()
            .error
            .expect("invalid id");
        assert_eq!(error.key.as_deref(), Some("outputs.priority[0].id"));
    }

    #[test]
    fn pinned_and_hidden_apps_round_trip_and_identifiers_allow_platform_names() {
        let temp = TempDir::new();
        let path = temp.path.join("config.toml");
        let manager = ConfigManager::open(path.clone());
        let mut apps = manager.config().apps;
        apps.pinned_apps.push(ExcludedApp {
            name: "Spotify".to_string(),
            identifier: "spotify.exe".to_string(),
        });
        apps.hidden_apps.push(ExcludedApp {
            name: "Some App".to_string(),
            identifier: "Some App.exe".to_string(),
        });
        apps.excluded_apps.push(ExcludedApp {
            name: "Firefox".to_string(),
            identifier: "firefox".to_string(),
        });
        manager.set_section("apps", &apps).expect("save");
        let reloaded = ConfigManager::open(path.clone()).snapshot();
        assert!(reloaded.error.is_none(), "{:?}", reloaded.error);
        assert_eq!(reloaded.config.apps.pinned_apps, apps.pinned_apps);
        assert_eq!(reloaded.config.apps.hidden_apps, apps.hidden_apps);
        assert_eq!(reloaded.config.apps.excluded_apps, apps.excluded_apps);
        let saved = fs::read_to_string(&path).unwrap();
        assert!(saved.contains("pinned_apps"), "{saved}");
        assert!(saved.contains("hidden_apps"), "{saved}");

        for invalid in ["", " lead", "trail "] {
            let text = format!(
                "[apps]\nhidden_apps = [{{ name = \"Bad\", identifier = \"{invalid}\" }}]\n"
            );
            fs::write(&path, text).unwrap();
            let snapshot = ConfigManager::open(path.clone()).snapshot();
            let error = snapshot.error.expect("control character or space");
            assert_eq!(error.key.as_deref(), Some("apps.hidden_apps[0].identifier"));
        }
        assert!(validate_app_identifier("bad\u{7}id").is_err());
        fs::write(
            &path,
            format!(
                "[apps]\nexcluded_apps = [{{ name = \"Bad\", identifier = \"{}\" }}]\n",
                "a".repeat(257)
            ),
        )
        .unwrap();
        assert!(ConfigManager::open(path).snapshot().error.is_some());
    }

    // `fs::write` truncates first. Under load the watcher can read that empty
    // file (defaults, reminder 3) before the text lands, so skip until the value
    // we wrote shows up.
    fn wait_for_reminder(receiver: &mpsc::Receiver<ConfigSnapshot>, months: u8) -> ConfigSnapshot {
        let deadline = std::time::Instant::now() + Duration::from_secs(3);
        loop {
            let left = deadline.saturating_duration_since(std::time::Instant::now());
            let snapshot = receiver.recv_timeout(left).expect("outside edit reported");
            if snapshot.config.general.reminder_months == months {
                return snapshot;
            }
        }
    }

    #[test]
    fn own_writes_are_not_reported_as_outside_edits() {
        let temp = TempDir::new();
        let path = temp.path.join("config.toml");
        let manager = ConfigManager::open(path.clone());
        let (sender, receiver) = mpsc::channel();
        let callback_sender = sender.clone();
        manager
            .watch(move |snapshot| {
                let _ = callback_sender.send(snapshot);
            })
            .expect("watch");
        // A sentinel outside edit proves the watcher is live before the own-write check.
        fs::write(&path, "[general]\nreminder_months = 0\n").unwrap();
        wait_for_reminder(&receiver, 0);

        let mut general = manager.config().general;
        general.reminder_months = 6;
        manager.set_section("general", &general).expect("own save");
        assert!(
            receiver.recv_timeout(Duration::from_millis(500)).is_err(),
            "own atomic write must not fire an outside-edit callback"
        );

        std::thread::sleep(Duration::from_millis(50));
        fs::write(&path, "[general]\nreminder_months = 1\n").unwrap();
        let snapshot = wait_for_reminder(&receiver, 1);
        assert_eq!(snapshot.config.general.reminder_months, 1);

        let mut general = manager.config().general;
        general.reminder_months = 0;
        manager.set_section("general", &general).expect("own save");
        assert!(
            receiver.recv_timeout(Duration::from_millis(500)).is_err(),
            "own write after outside edit must stay silent"
        );
    }

    #[test]
    fn shortcuts_load_normalised_and_bad_lines_name_the_line() {
        let temp = TempDir::new();
        let path = temp.path.join("config.toml");
        fs::write(
            &path,
            "version = 1\n[shortcuts]\n\"ctrl+alt+o\" = \"output next\"\n\"Ctrl+Alt+1\" = \"output set 'Desk Speakers'\"\n",
        )
        .unwrap();
        let manager = ConfigManager::open(path.clone());
        let snapshot = manager.snapshot();
        assert!(snapshot.error.is_none(), "{:?}", snapshot.error);
        assert!(snapshot.warnings.is_empty(), "{:?}", snapshot.warnings);
        assert_eq!(
            snapshot
                .config
                .shortcuts
                .0
                .get("Ctrl+Alt+O")
                .map(String::as_str),
            Some("output next")
        );
        assert_eq!(
            snapshot
                .config
                .shortcuts
                .0
                .get("Ctrl+Alt+1")
                .map(String::as_str),
            Some("output set 'Desk Speakers'")
        );

        for (text, line, needle) in [
            (
                "version = 1\n[shortcuts]\n\"Ctrl+Alt+O\" = \"status\"\n",
                3,
                "not a shortcut action",
            ),
            (
                "version = 1\n[shortcuts]\n\"Ctrl+Alt+Hyper\" = \"output next\"\n",
                3,
                "not a shortcut key",
            ),
            (
                "version = 1\n[shortcuts]\n\"Ctrl+Alt+O\" = \"output next\"\n\"ctrl+alt+o\" = \"volume up\"\n",
                4,
                "same shortcut",
            ),
        ] {
            fs::write(&path, text).unwrap();
            let snapshot = ConfigManager::open(path.clone()).snapshot();
            let error = snapshot.error.unwrap_or_else(|| panic!("{text:?}"));
            assert_eq!(error.code, "config.invalid");
            assert_eq!(error.line, Some(line), "{text:?}: {}", error.message);
            assert!(error.message.contains(needle), "{}", error.message);
        }
    }

    #[test]
    fn removing_a_shortcut_in_the_app_removes_only_that_entry() {
        let temp = TempDir::new();
        let path = temp.path.join("config.toml");
        fs::write(
            &path,
            "# header\nversion = 1\n\n[shortcuts]\n# keep this note\n\"Ctrl+Alt+O\" = \"output next\"\n\"Ctrl+Alt+V\" = \"volume up\"\n\n[general]\nreminder_months = 3\n",
        )
        .unwrap();
        let manager = ConfigManager::open(path.clone());
        let mut shortcuts = manager.config().shortcuts;
        shortcuts.0.remove("Ctrl+Alt+O");
        manager.set_section("shortcuts", &shortcuts).expect("save");
        let saved = fs::read_to_string(&path).unwrap();
        assert!(!saved.contains("Ctrl+Alt+O"), "{saved}");
        assert!(saved.contains("\"Ctrl+Alt+V\" = \"volume up\""), "{saved}");
        assert!(saved.contains("# keep this note"), "{saved}");
        assert!(saved.contains("# header"), "{saved}");
        assert!(saved.contains("[general]\nreminder_months = 3"), "{saved}");
        let reloaded = ConfigManager::open(path).config().shortcuts;
        assert!(!reloaded.0.contains_key("Ctrl+Alt+O"));
        assert_eq!(
            reloaded.0.get("Ctrl+Alt+V").map(String::as_str),
            Some("volume up")
        );
    }

    #[test]
    fn adding_the_first_shortcut_creates_the_table_with_a_quoted_key() {
        let temp = TempDir::new();
        let path = temp.path.join("config.toml");
        fs::write(&path, "version = 1\n[general]\nreminder_months = 3\n").unwrap();
        let manager = ConfigManager::open(path.clone());
        let mut shortcuts = manager.config().shortcuts;
        shortcuts
            .0
            .insert("Ctrl+Alt+O".to_string(), "output next".to_string());
        manager.set_section("shortcuts", &shortcuts).expect("save");
        let saved = fs::read_to_string(&path).unwrap();
        assert!(saved.contains("[shortcuts]"), "{saved}");
        assert!(
            saved.contains("\"Ctrl+Alt+O\" = \"output next\""),
            "{saved}"
        );
        assert!(saved.contains("reminder_months = 3"), "{saved}");
        let reloaded = ConfigManager::open(path).snapshot();
        assert!(reloaded.error.is_none(), "{:?}", reloaded.error);
        assert_eq!(
            reloaded
                .config
                .shortcuts
                .0
                .get("Ctrl+Alt+O")
                .map(String::as_str),
            Some("output next")
        );
    }

    #[test]
    fn adding_a_shortcut_in_the_app_keeps_an_unseen_hand_added_entry() {
        let temp = TempDir::new();
        let path = temp.path.join("config.toml");
        fs::write(
            &path,
            "version = 1\n[shortcuts]\n\"Ctrl+Alt+O\" = \"output next\"\n\"Ctrl+Alt+V\" = \"volume up\"\n",
        )
        .unwrap();
        let manager = ConfigManager::open(path.clone());
        // Hand-added on disk, watcher has not reported it yet.
        fs::write(
            &path,
            "version = 1\n[shortcuts]\n\"Ctrl+Alt+O\" = \"output next\"\n\"Ctrl+Alt+V\" = \"volume up\"\n\"Ctrl+Alt+M\" = \"mute toggle\"\n",
        )
        .unwrap();
        let mut shortcuts = manager.config().shortcuts;
        shortcuts.0.remove("Ctrl+Alt+V");
        shortcuts
            .0
            .insert("Ctrl+Alt+B".to_string(), "correction toggle".to_string());
        manager.set_section("shortcuts", &shortcuts).expect("save");
        let saved = fs::read_to_string(&path).unwrap();
        assert!(
            saved.contains("\"Ctrl+Alt+M\" = \"mute toggle\""),
            "{saved}"
        );
        assert!(
            saved.contains("\"Ctrl+Alt+B\" = \"correction toggle\""),
            "{saved}"
        );
        assert!(
            saved.contains("\"Ctrl+Alt+O\" = \"output next\""),
            "{saved}"
        );
        assert!(!saved.contains("Ctrl+Alt+V"), "{saved}");
        let reloaded = ConfigManager::open(path).config().shortcuts;
        assert_eq!(
            reloaded.0.keys().map(String::as_str).collect::<Vec<_>>(),
            vec!["Ctrl+Alt+B", "Ctrl+Alt+M", "Ctrl+Alt+O"]
        );
    }

    #[test]
    fn every_key_validates_ranges_and_enums() {
        let cases = [
            ("[appearance]\ntheme = \"neon\"\n", "appearance.theme"),
            ("[appearance]\naccent = \"blue\"\n", "appearance.accent"),
            (
                "[appearance]\ntransparency = 101\n",
                "appearance.transparency",
            ),
            ("[appearance]\ndensity = \"tiny\"\n", "appearance.density"),
            (
                "[general]\nreminder_months = 2\n",
                "general.reminder_months",
            ),
            ("[outputs]\nfallback = \"loud\"\n", "outputs.fallback"),
            ("[apps]\nduck_level = -1\n", "apps.duck_level"),
            ("version = 2\n", "version"),
        ];
        let temp = TempDir::new();
        for (index, (text, key)) in cases.iter().enumerate() {
            let path = temp.path.join(format!("case-{index}.toml"));
            fs::write(&path, text).unwrap();
            let error = ConfigManager::open(path)
                .snapshot()
                .error
                .unwrap_or_else(|| panic!("expected error for {text:?}"));
            assert_eq!(error.key.as_deref(), Some(*key), "case {text:?}");
            assert!(error.line.is_some(), "case {text:?} needs a line");
        }
    }
}
