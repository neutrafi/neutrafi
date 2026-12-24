use super::{
    de, de_accent, de_identifier, de_non_empty, de_optional_id, de_percent, de_reminder_months,
    de_talk_apps, de_version, fmt, BTreeMap, ConfigProblem, Deserialize, Deserializer, Serialize,
    CONFIG_VERSION,
};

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

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct OutputsConfig {
    pub follow_system_output: bool,
    pub fallback: FallbackPolicy,
    pub priority: Vec<PriorityOutput>,
    pub return_when_reappears: bool,
    /// macOS and Linux: with Neutrafi off, step aside so apps reach the output directly.
    pub bit_perfect_when_off: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct VolumeKeysConfig {
    pub enabled: bool,
    /// macOS: take the keys from the system instead of listening to them.
    pub take_over: bool,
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

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct EqConfig {
    pub online_search: bool,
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
    pub eq: EqConfig,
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
    return_when_reappears: false,
    bit_perfect_when_off: false
});
defaults!(VolumeKeysConfig {
    enabled: true,
    take_over: false
});
defaults!(RemoteConfig { enabled: false });
defaults!(EqConfig {
    online_search: false
});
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
    eq: EqConfig::default(),
    apps: AppsConfig::default(),
    hud: HudConfig::default(),
    window: WindowConfig::default(),
    diagnostics: DiagnosticsConfig::default(),
    shortcuts: ShortcutsConfig::default(),
});

#[derive(Clone, Debug, Serialize)]
pub struct ConfigSnapshot {
    pub config: UserConfig,
    pub path: String,
    pub error: Option<ConfigProblem>,
    pub warnings: Vec<ConfigProblem>,
}
