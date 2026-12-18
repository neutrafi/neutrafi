//! Desktop-profile loading for Neutrafi Monitor Correction.
//!
//! The plugin can apply the profile that the desktop app is currently using.
//! Everything in this module runs on a background worker thread; the audio
//! thread only ever receives an already compiled [`BankSet`] through the
//! existing triple buffer.
//!
//! # Profile store
//!
//! The desktop app stores one JSON document per profile plus an `active.json`
//! pointer (see `rust/apps/desktop/src/profile_store.rs`):
//!
//! ```text
//! profiles/
//!   studio-room.json
//!   flat.json
//!   active.json        # { "id": "studio-room" }
//! ```
//!
//! The directory is the platform app-data directory for the identifier in
//! `rust/apps/desktop/tauri.conf.json` (`com.neutrafi.eq`), suffixed with
//! `profiles`. Set `NEUTRAFI_PROFILE_DIR` to override it (tests and local
//! development).
//!
//! # Double-correction heuristic
//!
//! The desktop pointer may record that systemwide correction is active:
//!
//! ```json
//! { "id": "studio-room", "systemwide": true, "outputDeviceUid": "..." }
//! ```
//!
//! The plugin sets [`ProfileStatus::systemwide_correction`] when
//! `systemwide`/`systemwideActive` is `true`, so a future editor can show the
//! product-mandated "Systemwide correction is also active" warning with a
//! **Disable systemwide** action. CLAP exposes no
//! host output-device identity, so the plugin cannot prove that the systemwide
//! correction targets the *same* output. The flag is therefore deliberately
//! conservative: any active systemwide correction raises it, even if it is
//! running on a different device. This may be a false positive, but the plugin
//! never silently bypasses itself. The optional `outputDeviceUid` field is
//! parsed and tolerated for forward compatibility; it is not used for a match
//! until a host API can provide the plugin's output device.
//!
//! # Conversion
//!
//! * The profile's correction (room **or** headphone, including per-channel
//!   bands) becomes an `nf-correction` [`CorrectionSettings`], compiled by
//!   [`nf_correction::CorrectionBank`]. It runs in the dedicated correction
//!   stage, before the plugin's target/tone stage.
//! * Parametric headphone corrections map directly to correction parametric
//!   bands. Graphic/response headphone corrections are sampled at the ten
//!   `nf-eq` graphic centres (31 Hz…16 kHz); outside the imported range the
//!   response is left at 0 dB, matching `nf-profile`'s "never extrapolate" rule.
//! * The preference target is fitted to the same ten graphic bands by sampling
//!   `nf-target`'s response. This is an approximate 10-band fit, not a
//!   parametric reconstruction of the target stages.
//! * The user EQ joins the target in the tone stage. Its parametric bands share
//!   the 16-band budget with the target fit; bands that do not fit are dropped
//!   with a note in the status rather than failing the whole profile.
//! * `safety.headroomDb` becomes attenuation in the tone bank preamp.
//! * Legacy stored-correction documents predate the split and still contain the
//!   whole chain, so they are published as a single tone bank with a bit-exact
//!   pass-through Correction switch.

use std::io;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::Duration;

use nf_correction::{CorrectionBank as CorrectionCoreBank, CorrectionSettings, Producer};
use nf_eq::{
    GlobalEq, GRAPHIC_BAND_COUNT, GRAPHIC_FREQUENCIES_HZ, MAX_GRAPHIC_GAIN_DB,
    MAX_PARAMETRIC_BANDS, MAX_PREAMP_DB, MIN_PREAMP_DB,
};
use nf_profile::{Profile, TargetRef};
use serde::{Deserialize, Serialize};

use crate::correction::parse_correction_json;
use crate::params::PluginParams;
use crate::processor::{BankSet, ToneBank};
use crate::snapshot::{graph_frequencies, EditorSnapshot};
use crate::target::{TargetMode, TargetSettings};

/// File name of the active-profile pointer inside the profiles directory.
pub const ACTIVE_FILE: &str = "active.json";
/// Upper bound for the persisted profile selection JSON.
pub const MAX_PROFILE_SETTINGS_BYTES: usize = 4 * 1024;
/// Upper bound for one profile document before any parsing.
pub const MAX_PROFILE_JSON_BYTES: usize = 1024 * 1024;
/// Upper bound for `active.json`.
pub const MAX_ACTIVE_JSON_BYTES: usize = 16 * 1024;
/// Upper bound for a correction JSON file loaded from disk.
pub const MAX_CORRECTION_FILE_BYTES: usize = 1024 * 1024;
/// Maximum profile id length accepted from plugin state or `active.json`.
pub const MAX_PROFILE_ID_LEN: usize = 64;
/// How often the worker re-reads the desktop pointer in follow/fixed mode.
/// The editor spec says profile changes appear within 300 ms.
const PROFILE_POLL_INTERVAL: Duration = Duration::from_millis(300);

/// The desktop app identifier from `rust/apps/desktop/tauri.conf.json`.
///
/// Keep this in sync when the app identifier changes; the plugin store path
/// depends on it.
pub const DESKTOP_APP_IDENTIFIER: &str = "com.neutrafi.eq";

/// Which correction source the plugin should apply.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ProfileMode {
    /// Apply the portable correction document stored with the plugin state.
    /// This is the default so existing sessions keep working unchanged.
    #[default]
    StoredCorrection,
    /// Follow the desktop app's `active.json`.
    FollowActiveDesktop,
    /// Load one specific profile id from the desktop profile store.
    Fixed,
}

impl ProfileMode {
    /// Stable lowercase identifier used in the persisted selection.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::StoredCorrection => "storedCorrection",
            Self::FollowActiveDesktop => "followActiveDesktop",
            Self::Fixed => "fixed",
        }
    }
}

/// Persisted profile selection.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProfileSelection {
    /// Which source to use.
    #[serde(default)]
    pub mode: ProfileMode,
    /// Profile id for [`ProfileMode::Fixed`]; cleared for the other modes.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub profile_id: Option<String>,
}

impl ProfileSelection {
    /// Parse a persisted selection, rejecting oversized or invalid documents.
    ///
    /// Runs on the control thread (and in tests); it is never called from
    /// `process()`.
    pub fn from_json(text: &str) -> Result<Self, ProfileLoadError> {
        if text.len() > MAX_PROFILE_SETTINGS_BYTES {
            return Err(ProfileLoadError::TooLarge {
                path: "profile-settings".to_string(),
                len: text.len(),
                max: MAX_PROFILE_SETTINGS_BYTES,
            });
        }

        let mut selection: Self = serde_json::from_str(text)?;
        selection.validate()?;
        Ok(selection)
    }

    /// Serialise to the compact JSON stored in the plugin state.
    ///
    /// # Panics
    ///
    /// Never in practice: the selection holds only strings and enums, which
    /// always serialise.
    pub fn to_json(&self) -> String {
        serde_json::to_string(self).expect("a profile selection always serialises")
    }

    /// Validate and normalise the selection.
    pub fn validate(&mut self) -> Result<(), ProfileLoadError> {
        match self.mode {
            ProfileMode::Fixed => {
                let id = self
                    .profile_id
                    .as_deref()
                    .ok_or(ProfileLoadError::MissingProfileId)?;
                validate_profile_id(id)?;
            }
            ProfileMode::StoredCorrection | ProfileMode::FollowActiveDesktop => {
                // A future UI may keep the last fixed id around while switching
                // modes. It is meaningless outside `Fixed`, so drop it instead
                // of persisting a stale value.
                self.profile_id = None;
            }
        }
        Ok(())
    }
}

/// Runtime state of the profile loader, exposed for the future editor.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum ProfileRuntimeState {
    /// The first load has not completed yet.
    Loading,
    /// Following the stored correction document.
    StoredCorrection,
    /// A desktop profile is loaded and applied.
    Loaded,
    /// No profile is active in the desktop app.
    NoProfile,
    /// Loading failed; the last good bank (if any) is still applied.
    Error,
}

/// Read-only status for the future plugin editor.
///
/// nice-plug has no arbitrary host-visible text parameter, so this lives behind
/// [`crate::MonitorCorrection::profile_status`] for the future editor. The
/// audio thread never reads it.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ProfileStatus {
    /// Selection this status describes.
    pub selection: ProfileSelection,
    /// Loader state.
    pub state: ProfileRuntimeState,
    /// Profile display name, when one was loaded.
    pub profile_name: Option<String>,
    /// Profile id, when one was loaded.
    pub profile_id: Option<String>,
    /// Sample rate the profile was designed for.
    pub designed_sample_rate: Option<u32>,
    /// The profile's design rate differs from the host rate. The correction is
    /// still applied with coefficients recomputed at the host rate; a future
    /// editor can show the product's "re-design it in Neutrafi" copy.
    pub sample_rate_mismatch: bool,
    /// The desktop reports that systemwide correction is also active. See the
    /// module-level double-correction heuristic.
    pub systemwide_correction: bool,
    /// Optional output device recorded by the desktop pointer.
    pub systemwide_device_uid: Option<String>,
    /// Human-readable detail: notes on success, the error on failure.
    pub detail: String,
    /// Monotonic revision, incremented on every refresh.
    pub revision: u64,
}

impl ProfileStatus {
    /// Initial status before the first load completes.
    pub fn initial(selection: ProfileSelection) -> Self {
        Self {
            selection,
            state: ProfileRuntimeState::Loading,
            profile_name: None,
            profile_id: None,
            designed_sample_rate: None,
            sample_rate_mismatch: false,
            systemwide_correction: false,
            systemwide_device_uid: None,
            detail: "Waiting for the first profile load".to_string(),
            revision: 0,
        }
    }

    /// Compact JSON for a future editor or diagnostics dump.
    ///
    /// # Panics
    ///
    /// Never in practice: the status holds only plain values, which always
    /// serialise.
    pub fn to_json(&self) -> String {
        serde_json::to_string(self).expect("a profile status always serialises")
    }
}

/// Errors from resolving and loading a desktop profile.
#[derive(Debug, thiserror::Error)]
pub enum ProfileLoadError {
    #[error("I/O error at `{path}`: {source}")]
    Io {
        path: String,
        #[source]
        source: io::Error,
    },
    #[error("JSON error: {0}")]
    Json(#[from] serde_json::Error),
    #[error("invalid profile document: {0}")]
    Profile(#[from] nf_profile::ProfileError),
    #[error("EQ document is invalid: {0}")]
    Eq(#[from] nf_eq::EqError),
    #[error("`{path}` is {len} bytes, above the {max}-byte limit")]
    TooLarge {
        path: String,
        len: usize,
        max: usize,
    },
    #[error("profile id `{0}` is invalid")]
    InvalidProfileId(String),
    #[error("a fixed profile selection needs a profile id")]
    MissingProfileId,
    #[error("the desktop profile store was not found")]
    StoreMissing,
    #[error("the desktop app has no active profile")]
    ActiveMissing,
    #[error("profile `{id}` does not match the requested profile id `{requested}`")]
    IdMismatch { id: String, requested: String },
    #[error("correction stage: {0}")]
    Correction(String),
}

/// One entry in the editor's desktop-profile picker.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProfileListEntry {
    /// Stable profile id (filename stem).
    pub id: String,
    /// User-visible profile name.
    pub name: String,
}

/// A profile that has been validated and split into the correction and tone
/// stages.
#[derive(Debug, Clone)]
pub struct LoadedProfile {
    /// Stable profile id.
    pub id: String,
    /// User-visible name.
    pub name: String,
    /// Sample rate the profile was designed for.
    pub designed_sample_rate: u32,
    /// Dedicated correction stage: room or headphone parametric bands,
    /// including per-channel bands and the correction design's preamp. A
    /// sampled graphic headphone correction is not in here; see
    /// `correction_graphic_db`.
    pub correction: CorrectionSettings,
    /// ISO-centre gains of a sampled graphic/response headphone correction.
    /// They are merged with the target and user gains into the tone stage's
    /// graphic biquads, one per centre.
    pub correction_graphic_db: [f32; GRAPHIC_BAND_COUNT],
    pub channel_delay_ms: [f32; 2],
    /// Automatic headroom switch, from the profile's `safety.autoGain`.
    pub auto_headroom: bool,
    /// Tone stage: selected target, user EQ and safety headroom. This is the
    /// document compiled into the plugin's tone bank after correction.
    pub tone_eq: GlobalEq,
    /// The same tone document without the target stage. The editor graph uses
    /// it to draw correction-only response.
    pub tone_eq_without_target: GlobalEq,
    /// Target selected for this load. `None` in Profile mode without a target.
    pub target: Option<TargetRef>,
    /// Whether the desktop pointer reports systemwide correction as active.
    pub systemwide_correction: bool,
    /// Optional output device recorded with a systemwide correction. Parsed for
    /// forward compatibility; the plugin cannot match it to a host output yet.
    pub systemwide_device_uid: Option<String>,
    /// Non-fatal conversion notes (band truncation, clamping, ...).
    pub notes: Vec<String>,
}

/// Resolve the desktop profile store directory.
///
/// `NEUTRAFI_PROFILE_DIR` wins so tests and development builds can point at a
/// fixture directory. The fallback mirrors Tauri's app-data directory for the
/// identifier in `rust/apps/desktop/tauri.conf.json`.
pub fn desktop_profiles_dir() -> Option<PathBuf> {
    if let Some(override_dir) = std::env::var_os("NEUTRAFI_PROFILE_DIR") {
        return Some(PathBuf::from(override_dir));
    }

    #[cfg(target_os = "macos")]
    {
        let home = std::env::var_os("HOME")?;
        Some(
            PathBuf::from(home)
                .join("Library/Application Support")
                .join(DESKTOP_APP_IDENTIFIER)
                .join("profiles"),
        )
    }

    #[cfg(target_os = "windows")]
    {
        let appdata = std::env::var_os("APPDATA")?;
        Some(
            PathBuf::from(appdata)
                .join(DESKTOP_APP_IDENTIFIER)
                .join("profiles"),
        )
    }

    #[cfg(all(unix, not(target_os = "macos")))]
    {
        let base = xdg_data_home(|name| std::env::var_os(name))?;
        Some(base.join(DESKTOP_APP_IDENTIFIER).join("profiles"))
    }
}

/// Base data dir on Linux and other Unixes. Relative XDG values are ignored,
/// as the XDG spec and Tauri's path resolver do. Pure over `var` so the rules
/// are tested on every host.
#[cfg_attr(not(all(unix, not(target_os = "macos"))), allow(dead_code))]
fn xdg_data_home(var: impl Fn(&str) -> Option<std::ffi::OsString>) -> Option<PathBuf> {
    let absolute = |name| {
        var(name)
            .map(PathBuf::from)
            .filter(|path| path.is_absolute())
    };
    if let Some(data) = absolute("XDG_DATA_HOME") {
        return Some(data);
    }
    Some(PathBuf::from(var("HOME")?).join(".local/share"))
}

/// Validate a profile id before it is ever joined onto a path.
///
/// The desktop `ProfileStore` uses the same alphabet, so anything valid there
/// is accepted here; `..`, `/`, `\`, NUL and absolute paths are rejected.
pub fn validate_profile_id(id: &str) -> Result<(), ProfileLoadError> {
    let valid = !id.is_empty()
        && id.len() <= MAX_PROFILE_ID_LEN
        && id.chars().all(|character| {
            character.is_ascii_alphanumeric() || character == '-' || character == '_'
        });
    if valid {
        Ok(())
    } else {
        Err(ProfileLoadError::InvalidProfileId(id.to_string()))
    }
}

/// List the desktop profiles available in a store.
///
/// Files are validated and parsed before they appear in the picker so a
/// corrupt document cannot be selected and then fail silently. This runs on
/// the profile worker or the editor GUI thread, never in `process()`.
pub fn list_profiles(profiles_dir: &Path) -> Vec<ProfileListEntry> {
    let Ok(entries) = std::fs::read_dir(profiles_dir) else {
        return Vec::new();
    };

    let mut profiles = Vec::new();
    for entry in entries.flatten().take(256) {
        let path = entry.path();
        if path.extension().and_then(|value| value.to_str()) != Some("json") {
            continue;
        }
        let Some(id) = path.file_stem().and_then(|value| value.to_str()) else {
            continue;
        };
        if id == "active" || validate_profile_id(id).is_err() {
            continue;
        }
        let Ok(text) = read_capped(&path, MAX_PROFILE_JSON_BYTES) else {
            continue;
        };
        let Ok(profile) = Profile::from_json(&text) else {
            continue;
        };
        profiles.push(ProfileListEntry {
            id: profile.id,
            name: profile.name,
        });
    }

    profiles.sort_by(|left, right| {
        left.name
            .to_lowercase()
            .cmp(&right.name.to_lowercase())
            .then_with(|| left.id.cmp(&right.id))
    });
    profiles.truncate(128);
    profiles
}

/// Read and validate only the `active.json` pointer.
fn read_active_pointer(profiles_dir: &Path) -> Result<ActivePointer, ProfileLoadError> {
    let path = profiles_dir.join(ACTIVE_FILE);
    let text = read_capped(&path, MAX_ACTIVE_JSON_BYTES)?;
    let pointer: ActivePointer = serde_json::from_str(&text)?;
    validate_profile_id(&pointer.id)?;
    Ok(pointer)
}

/// Load the profile pointed at by `active.json`.
#[allow(dead_code)] // convenience path used by tests and embedders
pub fn load_active_profile(profiles_dir: &Path) -> Result<LoadedProfile, ProfileLoadError> {
    load_active_profile_with_target(profiles_dir, &TargetSettings::default())
}

/// Load the active profile with an explicit target override.
pub fn load_active_profile_with_target(
    profiles_dir: &Path,
    target: &TargetSettings,
) -> Result<LoadedProfile, ProfileLoadError> {
    let pointer = read_active_pointer(profiles_dir)?;

    let mut loaded = load_profile_by_id_with_target(profiles_dir, &pointer.id, target)?;
    loaded.systemwide_correction = pointer.systemwide_correction();
    loaded.systemwide_device_uid = pointer.systemwide_device_uid.clone();
    Ok(loaded)
}

/// Load one specific profile id from the store.
#[allow(dead_code)] // convenience path used by tests and embedders
pub fn load_profile_by_id(
    profiles_dir: &Path,
    id: &str,
) -> Result<LoadedProfile, ProfileLoadError> {
    load_profile_by_id_with_target(profiles_dir, id, &TargetSettings::default())
}

/// Load one specific profile id with an explicit target override.
pub fn load_profile_by_id_with_target(
    profiles_dir: &Path,
    id: &str,
    target: &TargetSettings,
) -> Result<LoadedProfile, ProfileLoadError> {
    validate_profile_id(id)?;
    let path = profiles_dir.join(format!("{id}.json"));
    let text = read_capped(&path, MAX_PROFILE_JSON_BYTES)?;
    let profile = Profile::from_json(&text)?;
    if profile.id != id {
        return Err(ProfileLoadError::IdMismatch {
            id: profile.id,
            requested: id.to_string(),
        });
    }

    let selected_target = target.resolved(Some(&profile.tone.target));
    // Room correction is designed toward the profile's own target, so in
    // Profile mode the target is already in the correction bank. Adding it
    // again in the tone stage would count it twice.
    let selected_target = match (&profile.correction, &target.mode) {
        (nf_profile::Correction::Room(_), TargetMode::Profile) => None,
        _ => selected_target,
    };
    // Room and headphone corrections share the same dedicated stage; the
    // conversion (including graphic/response sampling and per-channel bands)
    // lives in `nf-correction` so the plugin cannot drift from the desktop.
    let (correction, correction_graphic_db) = CorrectionSettings::from_profile_split(&profile)
        .map_err(|error| ProfileLoadError::Correction(error.to_string()))?;
    let (tone_eq_without_target, mut notes) = compose_tone_eq(&profile, None)?;
    let (tone_eq, target_notes) = compose_tone_eq(&profile, selected_target.as_ref())?;
    notes.extend(target_notes);
    let channel_delay_ms = match &profile.correction {
        nf_profile::Correction::Room(room) => {
            [room.channel_delay_ms.left, room.channel_delay_ms.right]
        }
        _ => [0.0; 2],
    };
    let auto_headroom = profile.safety.auto_gain;
    Ok(LoadedProfile {
        channel_delay_ms,
        auto_headroom,
        id: profile.id,
        name: profile.name,
        designed_sample_rate: profile.output.sample_rate,
        correction,
        correction_graphic_db,
        tone_eq,
        tone_eq_without_target,
        target: selected_target,
        systemwide_correction: false,
        systemwide_device_uid: None,
        notes,
    })
}

/// Convert the profile's tone stage using its own target. Kept as the
/// pre-editor entry point for tests and callers that do not override the target.
#[allow(dead_code)]
pub fn compose_profile_tone(
    profile: &Profile,
) -> Result<(GlobalEq, Vec<String>), ProfileLoadError> {
    compose_tone_eq(profile, Some(&profile.tone.target))
}

/// Convert a validated profile into the plugin's target/tone `nf-eq` document.
///
/// The profile's correction is *not* included: it is compiled into the
/// dedicated `nf-correction` bank instead. This function therefore only
/// contains the target fit, the user EQ and the safety headroom.
///
/// Deterministic and allocation-light: it runs once per profile load on the
/// background worker, never in `process()`.
pub fn compose_tone_eq(
    profile: &Profile,
    target: Option<&TargetRef>,
) -> Result<(GlobalEq, Vec<String>), ProfileLoadError> {
    let mut eq = GlobalEq::default();
    let mut notes = Vec::new();
    let mut preamp_db = 0.0_f64;

    if let Some(target) = target {
        apply_target_to_eq(&mut eq, target);
    }

    if profile.tone.user_eq.enabled {
        preamp_db += f64::from(profile.tone.user_eq.preamp_db);
        if profile.tone.user_eq.graphic.enabled {
            for (target, source) in eq
                .graphic
                .bands_db
                .iter_mut()
                .zip(profile.tone.user_eq.graphic.bands_db.iter())
            {
                *target += source;
            }
        }
        if profile.tone.user_eq.parametric.enabled {
            for band in &profile.tone.user_eq.parametric.bands {
                if eq.parametric.bands.len() >= MAX_PARAMETRIC_BANDS {
                    notes.push(format!(
                        "user EQ band at {:.1} Hz was dropped: the {MAX_PARAMETRIC_BANDS}-band limit is already used",
                        band.frequency_hz
                    ));
                    continue;
                }
                eq.parametric.bands.push(band.clone());
            }
        }
    }

    // The profile's static safety headroom is attenuation only. `autoGain` is
    // the desktop's instruction for recomputing that value when the profile
    // changes; whichever value it stored is what the plugin applies.
    preamp_db -= f64::from(profile.safety.headroom_db);

    finalize_eq(eq, preamp_db, notes)
}

/// Add a target response to an existing `nf-eq` document at the ten graphic
/// band centres. This is the same approximate 10-band fit used for profiles.
pub fn apply_target_to_eq(eq: &mut GlobalEq, target: &TargetRef) {
    for (band, frequency_hz) in eq
        .graphic
        .bands_db
        .iter_mut()
        .zip(GRAPHIC_FREQUENCIES_HZ.iter())
    {
        let response_db = target.response_db(f64::from(*frequency_hz));
        if response_db.is_finite() {
            *band += response_db as f32;
        }
    }
    eq.graphic.enabled = true;
}

fn finalize_eq(
    mut eq: GlobalEq,
    preamp_db: f64,
    mut notes: Vec<String>,
) -> Result<(GlobalEq, Vec<String>), ProfileLoadError> {
    let clamped_preamp = preamp_db.clamp(f64::from(MIN_PREAMP_DB), f64::from(MAX_PREAMP_DB));
    if (clamped_preamp - preamp_db).abs() > f64::EPSILON {
        notes.push(format!(
            "tone preamp {preamp_db:.1} dB was clamped to {clamped_preamp:.1} dB"
        ));
    }
    eq.preamp_db = clamped_preamp as f32;

    for (index, gain_db) in eq.graphic.bands_db.iter_mut().enumerate() {
        let clamped = gain_db.clamp(-MAX_GRAPHIC_GAIN_DB, MAX_GRAPHIC_GAIN_DB);
        if (clamped - *gain_db).abs() > f32::EPSILON {
            notes.push(format!(
                "graphic band {} was clamped from {:.1} dB to {:.1} dB",
                GRAPHIC_FREQUENCIES_HZ[index], gain_db, clamped
            ));
            *gain_db = clamped;
        }
    }

    eq.graphic.enabled = true;
    eq.parametric.enabled = true;
    eq.validate()?;

    if eq.graphic.bands_db.len() != GRAPHIC_BAND_COUNT {
        // `GraphicEq::default()` and `validate()` guarantee this; the check is
        // here so a future schema change fails loudly on the worker instead of
        // producing a bank with missing bands.
        return Err(ProfileLoadError::Eq(
            nf_eq::EqError::InvalidGraphicBandCount(eq.graphic.bands_db.len()),
        ));
    }

    Ok((eq, notes))
}

/// The subset of `active.json` the plugin understands.
///
/// Unknown fields are ignored so the desktop app can grow the pointer without
/// breaking older plugins.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct ActivePointer {
    id: String,
    #[serde(default, alias = "systemwideActive", alias = "systemwideCorrection")]
    systemwide: Option<bool>,
    #[serde(default, alias = "outputDeviceUid", alias = "systemwideOutput")]
    systemwide_device_uid: Option<String>,
}

impl ActivePointer {
    fn systemwide_correction(&self) -> bool {
        self.systemwide.unwrap_or(false)
    }
}

fn read_capped(path: &Path, max: usize) -> Result<String, ProfileLoadError> {
    let display = path.display().to_string();
    let metadata = match std::fs::metadata(path) {
        Ok(metadata) => metadata,
        Err(source) => {
            return Err(ProfileLoadError::Io {
                path: display,
                source,
            })
        }
    };
    if metadata.len() > max as u64 {
        return Err(ProfileLoadError::TooLarge {
            path: display,
            len: metadata.len() as usize,
            max,
        });
    }

    let bytes = match std::fs::read(path) {
        Ok(bytes) => bytes,
        Err(source) => {
            return Err(ProfileLoadError::Io {
                path: display,
                source,
            })
        }
    };
    // The file may have grown between the metadata check and the read.
    if bytes.len() > max {
        return Err(ProfileLoadError::TooLarge {
            path: display,
            len: bytes.len(),
            max,
        });
    }

    String::from_utf8(bytes).map_err(|error| ProfileLoadError::Io {
        path: display,
        source: io::Error::new(io::ErrorKind::InvalidData, error.utf8_error()),
    })
}

/// Read and validate one correction file on the worker thread. The reader cap
/// applies before parsing; the stored-correction parser keeps its own limit
/// and validation.
fn read_correction_file(path: &Path, sample_rate: u32) -> Result<String, String> {
    let text = read_capped(path, MAX_CORRECTION_FILE_BYTES).map_err(|error| error.to_string())?;
    let eq = parse_correction_json(&text).map_err(|error| error.to_string())?;
    ToneBank::from_settings(sample_rate, &eq).map_err(|error| error.to_string())?;
    Ok(text)
}

/// A load request handed to the background worker.
#[derive(Debug, Clone)]
pub struct WorkerRequest {
    /// Host sample rate the bank is compiled for.
    pub sample_rate: u32,
    /// Which correction source to use.
    pub selection: ProfileSelection,
    /// The portable correction document stored in plugin state, used by
    /// [`ProfileMode::StoredCorrection`].
    pub fallback_correction_json: String,
    /// Explicit profile store directory. `None` resolves the platform default
    /// (or `NEUTRAFI_PROFILE_DIR`); tests and embedders can pass one.
    pub profiles_dir: Option<PathBuf>,
    /// Target curve and Preference amounts selected in the editor.
    pub target: TargetSettings,
}

/// Response curves computed by the worker for the editor graph.
#[derive(Clone, Debug)]
struct CurvePreview {
    correction_db: Vec<f32>,
    target_db: Vec<f32>,
    result_db: Vec<f32>,
    max_boost_db: f32,
}

impl CurvePreview {
    fn compute(
        correction_bank: &CorrectionCoreBank,
        tone_bank: &ToneBank,
        tone_without_target: &ToneBank,
        target: Option<&TargetRef>,
        headroom_active_db: f32,
    ) -> Self {
        let frequencies = graph_frequencies();
        // Correction view: profile correction plus user EQ/safety, without the
        // target. Result view: the complete correction + tone chain, plus the
        // automatic headroom the active branch plays.
        let correction_db: Vec<f32> = frequencies
            .iter()
            .map(|frequency| {
                (correction_bank.response_db(*frequency)
                    + tone_without_target.response_db(*frequency))
                .clamp(-120.0, 48.0)
            })
            .collect();
        let target_db: Vec<f32> = frequencies
            .iter()
            .map(|frequency| {
                target
                    .map(|target| target.response_db(f64::from(*frequency)) as f32)
                    .unwrap_or(0.0)
                    .clamp(-120.0, 48.0)
            })
            .collect();
        let result_db: Vec<f32> = frequencies
            .iter()
            .map(|frequency| {
                (correction_bank.response_db(*frequency)
                    + tone_bank.response_db(*frequency)
                    + headroom_active_db)
                    .clamp(-120.0, 48.0)
            })
            .collect();
        let max_boost_db = correction_db
            .iter()
            .chain(result_db.iter())
            .copied()
            .fold(0.0_f32, f32::max);
        Self {
            correction_db,
            target_db,
            result_db,
            max_boost_db,
        }
    }

    fn flat() -> Self {
        let zeros = vec![0.0; graph_frequencies().len()];
        Self {
            correction_db: zeros.clone(),
            target_db: zeros.clone(),
            result_db: zeros,
            max_boost_db: 0.0,
        }
    }
}

/// Synchronous loader state, separated from the thread so it can be tested
/// deterministically without sleeping or racing a worker.
pub struct ProfileRuntime {
    selection: ProfileSelection,
    status: ProfileStatus,
    last_good: Option<LoadedProfile>,
    preview: CurvePreview,
    revision: u64,
    file_load_error: Option<String>,
    /// Latency of the bank currently published to the audio thread, kept on a
    /// profile load failure so the editor still shows the last good bank.
    latency_samples: u32,
}

impl ProfileRuntime {
    /// Create a runtime for one selection.
    pub fn new(selection: ProfileSelection) -> Self {
        Self {
            status: ProfileStatus::initial(selection.clone()),
            selection,
            last_good: None,
            preview: CurvePreview::flat(),
            revision: 0,
            file_load_error: None,
            latency_samples: 0,
        }
    }

    /// Replace the selection (for example after a plugin state load).
    pub fn set_selection(&mut self, selection: ProfileSelection) {
        self.selection = selection;
    }

    /// Current status.
    pub fn status(&self) -> ProfileStatus {
        let mut status = self.status.clone();
        if let Some(detail) = &self.file_load_error {
            status.state = ProfileRuntimeState::Error;
            status.detail = detail.clone();
            status.revision = self.revision;
        }
        status
    }

    /// Show the last Load file… failure as the current error. The last good
    /// bank stays published, and polling keeps the notice until a command
    /// clears it.
    pub fn report_file_error(&mut self, detail: String) {
        self.revision += 1;
        self.file_load_error = Some(detail);
    }

    /// Clear a latched file-load error after a new load or profile change.
    pub fn clear_file_error(&mut self) {
        self.file_load_error = None;
    }

    /// Build the editor snapshot from the last completed refresh.
    pub fn editor_snapshot(
        &self,
        sample_rate: u32,
        profiles: Vec<ProfileListEntry>,
        target: TargetSettings,
    ) -> EditorSnapshot {
        let mut snapshot = EditorSnapshot::for_sample_rate(sample_rate);
        snapshot.revision = self.revision;
        snapshot.status = self.status();
        snapshot.profiles = profiles;
        snapshot.target_mode = target.mode;
        snapshot.target_label = target.label().to_string();
        snapshot.correction_db = self.preview.correction_db.clone();
        snapshot.target_db = self.preview.target_db.clone();
        snapshot.result_db = self.preview.result_db.clone();
        snapshot.max_boost_db = self.preview.max_boost_db;
        snapshot.latency_samples = self.latency_samples;
        snapshot
    }

    /// Refresh the loaded bank with the default target (the pre-editor call).
    ///
    /// Returns `Some(banks)` when the new configuration is valid, and `None`
    /// when it is not. On failure the caller must keep publishing the previous
    /// banks; this function never returns a "flat" set on error, so a missing
    /// or corrupt profile cannot silently change the sound.
    #[allow(dead_code)] // tests and embedders; the worker uses refresh_with_target
    pub fn refresh(
        &mut self,
        sample_rate: u32,
        fallback_correction_json: &str,
        profiles_dir: Option<&Path>,
    ) -> Option<BankSet> {
        self.refresh_with_target(
            sample_rate,
            fallback_correction_json,
            profiles_dir,
            TargetSettings::default(),
        )
    }

    /// Refresh with an explicit target override.
    pub fn refresh_with_target(
        &mut self,
        sample_rate: u32,
        fallback_correction_json: &str,
        profiles_dir: Option<&Path>,
        target: TargetSettings,
    ) -> Option<BankSet> {
        self.revision += 1;

        match self.selection.mode {
            ProfileMode::StoredCorrection => {
                let base = match parse_correction_json(fallback_correction_json) {
                    Ok(eq) => eq,
                    Err(error) => {
                        self.status = self.base_status(ProfileRuntimeState::Error);
                        self.status.detail = format!(
                            "The stored correction is invalid ({error}); keeping the last good setting"
                        );
                        return None;
                    }
                };
                let selected_target = target.resolved(None);
                let mut applied = base.clone();
                if let Some(selected) = &selected_target {
                    apply_target_to_eq(&mut applied, selected);
                }
                let applied = match finalize_eq(applied, f64::from(base.preamp_db), Vec::new()) {
                    Ok((eq, _)) => eq,
                    Err(error) => {
                        self.status = self.base_status(ProfileRuntimeState::Error);
                        self.status.detail = format!("The selected target is invalid ({error})");
                        return None;
                    }
                };
                let tone_bank = match ToneBank::from_settings(sample_rate, &applied) {
                    Ok(bank) => bank,
                    Err(error) => {
                        self.status = self.base_status(ProfileRuntimeState::Error);
                        self.status.detail = format!("The stored correction is invalid ({error})");
                        return None;
                    }
                };
                let base_bank = match ToneBank::from_settings(sample_rate, &base) {
                    Ok(bank) => bank,
                    Err(error) => {
                        self.status = self.base_status(ProfileRuntimeState::Error);
                        self.status.detail = format!("The stored correction is invalid ({error})");
                        return None;
                    }
                };

                self.status = self.base_status(ProfileRuntimeState::StoredCorrection);
                self.status.detail = if selected_target.is_some() {
                    "Using the correction stored in the plugin state with the selected target"
                        .to_string()
                } else {
                    "Using the correction stored in the plugin state".to_string()
                };
                let flat_correction = CorrectionCoreBank::flat(sample_rate);
                // Stored documents have no safety block, so automatic headroom
                // keeps its default (on).
                let banks = BankSet::new(flat_correction, tone_bank, true);
                self.latency_samples = banks.correction.latency_samples() as u32;
                self.preview = CurvePreview::compute(
                    &flat_correction,
                    &tone_bank,
                    &base_bank,
                    selected_target.as_ref(),
                    banks.applied_headroom().active_db,
                );
                // Legacy documents contain the whole chain, so their Correction
                // switch keeps the original bit-exact pass-through.
                Some(banks)
            }
            ProfileMode::FollowActiveDesktop | ProfileMode::Fixed => {
                let Some(profiles_dir) = profiles_dir else {
                    return self.fail(ProfileLoadError::StoreMissing);
                };
                let result = match self.selection.mode {
                    ProfileMode::FollowActiveDesktop => {
                        load_active_profile_with_target(profiles_dir, &target)
                    }
                    ProfileMode::Fixed => match self.selection.profile_id.as_deref() {
                        Some(id) => load_profile_by_id_with_target(profiles_dir, id, &target),
                        None => Err(ProfileLoadError::MissingProfileId),
                    },
                    ProfileMode::StoredCorrection => unreachable!("matched above"),
                };

                match result {
                    Ok(mut loaded) => {
                        // The systemwide flag lives in active.json, not in the
                        // fixed profile document. Read it so the double-
                        // correction warning also works in fixed mode.
                        if self.selection.mode == ProfileMode::Fixed {
                            if let Ok(pointer) = read_active_pointer(profiles_dir) {
                                loaded.systemwide_correction = pointer.systemwide_correction();
                                loaded.systemwide_device_uid =
                                    pointer.systemwide_device_uid.clone();
                            }
                        }
                        let correction_bank =
                            match CorrectionCoreBank::from_settings_with_merged_graphic(
                                sample_rate,
                                &loaded.correction,
                                loaded.correction_graphic_db,
                            )
                            .and_then(|bank| {
                                bank.with_channel_delay_ms(loaded.channel_delay_ms).map_err(
                                    |error| {
                                        nf_correction::CorrectionError::Profile(error.to_string())
                                    },
                                )
                            }) {
                                Ok(bank) => bank,
                                Err(error) => {
                                    return self
                                        .fail(ProfileLoadError::Correction(error.to_string()));
                                }
                            };
                        // The tone graphic stage merges the correction gains into
                        // the same biquad as the target and user gains.
                        let merged_graphic = correction_bank.merged_graphic_db();
                        let tone_bank = match ToneBank::from_settings_with_correction(
                            sample_rate,
                            &loaded.tone_eq,
                            &merged_graphic,
                        ) {
                            Ok(bank) => bank,
                            Err(error) => {
                                return self.fail(ProfileLoadError::Eq(error));
                            }
                        };
                        let tone_without_target = match ToneBank::from_settings_with_correction(
                            sample_rate,
                            &loaded.tone_eq_without_target,
                            &merged_graphic,
                        ) {
                            Ok(bank) => bank,
                            Err(error) => {
                                return self.fail(ProfileLoadError::Eq(error));
                            }
                        };

                        self.status = self.base_status(ProfileRuntimeState::Loaded);
                        self.status.profile_name = Some(loaded.name.clone());
                        self.status.profile_id = Some(loaded.id.clone());
                        self.status.designed_sample_rate = Some(loaded.designed_sample_rate);
                        self.status.sample_rate_mismatch =
                            loaded.designed_sample_rate != sample_rate;
                        self.status.systemwide_correction = loaded.systemwide_correction;
                        self.status.systemwide_device_uid = loaded.systemwide_device_uid.clone();
                        self.status.detail = if loaded.notes.is_empty() {
                            "Profile loaded".to_string()
                        } else {
                            loaded.notes.join("; ")
                        };
                        let banks = BankSet::new(correction_bank, tone_bank, false)
                            .with_auto_headroom(loaded.auto_headroom);
                        self.latency_samples = banks.correction.latency_samples() as u32;
                        self.preview = CurvePreview::compute(
                            &correction_bank,
                            &tone_bank,
                            &tone_without_target,
                            loaded.target.as_ref(),
                            banks.applied_headroom().active_db,
                        );

                        // Polling re-reads the same files every 300 ms. Only
                        // publish when the resulting correction actually
                        // changed, otherwise the audio thread would reset its
                        // filter state (and click) on every poll.
                        let unchanged = self.last_good.as_ref().is_some_and(|previous| {
                            previous.id == loaded.id
                                && previous.designed_sample_rate == loaded.designed_sample_rate
                                && previous.correction == loaded.correction
                                && previous.correction_graphic_db == loaded.correction_graphic_db
                                && previous.channel_delay_ms == loaded.channel_delay_ms
                                && previous.auto_headroom == loaded.auto_headroom
                                && previous.tone_eq == loaded.tone_eq
                                && previous.tone_eq_without_target == loaded.tone_eq_without_target
                                && previous.target == loaded.target
                        });
                        self.last_good = Some(loaded);
                        if unchanged {
                            None
                        } else {
                            Some(banks)
                        }
                    }
                    Err(error) => self.fail(error),
                }
            }
        }
    }

    fn fail(&mut self, error: ProfileLoadError) -> Option<BankSet> {
        self.status = self.base_status(ProfileRuntimeState::Error);
        if let Some(last_good) = &self.last_good {
            self.status.profile_name = Some(last_good.name.clone());
            self.status.profile_id = Some(last_good.id.clone());
            self.status.designed_sample_rate = Some(last_good.designed_sample_rate);
            self.status.systemwide_correction = last_good.systemwide_correction;
            self.status.systemwide_device_uid = last_good.systemwide_device_uid.clone();
            self.status.detail = format!(
                "{error}; keeping the last good profile \"{}\"",
                last_good.name
            );
        } else {
            self.status.detail = format!("{error}; no previous profile, staying flat");
        }
        None
    }

    fn base_status(&self, state: ProfileRuntimeState) -> ProfileStatus {
        ProfileStatus {
            selection: self.selection.clone(),
            state,
            profile_name: None,
            profile_id: None,
            designed_sample_rate: None,
            sample_rate_mismatch: false,
            systemwide_correction: false,
            systemwide_device_uid: None,
            detail: String::new(),
            revision: self.revision,
        }
    }
}

enum WorkerCommand {
    Load(WorkerRequest),
    /// Read and validate one correction file on the worker thread.
    LoadFile(PathBuf),
    /// Rebuild from `PluginParams` on the worker thread.
    Reload,
    Shutdown,
}

/// Cloneable control handle the editor uses to ask the profile worker for an
/// immediate reload.
///
/// The handle is created with the plugin instance, before the worker starts,
/// so an editor opened by the host can queue the first refresh even if the host
/// queries the editor before `initialize()`.
#[derive(Clone)]
pub struct ProfileUpdateHandle {
    command_tx: Sender<WorkerCommand>,
}

impl ProfileUpdateHandle {
    /// Send a complete load request. Returns `false` when the worker has
    /// stopped (for example during plugin teardown).
    pub fn update(&self, request: WorkerRequest) -> bool {
        self.command_tx.send(WorkerCommand::Load(request)).is_ok()
    }

    /// Ask the worker to rebuild its request from the current plugin
    /// parameters on its own thread. This is the editor's path for profile and
    /// target changes; no request JSON is built on the GUI thread.
    pub fn reload(&self) -> bool {
        self.command_tx.send(WorkerCommand::Reload).is_ok()
    }

    /// Ask the worker to read and validate a correction file picked in the
    /// editor. File I/O and parsing stay off the GUI and audio threads.
    pub fn load_file(&self, path: PathBuf) -> bool {
        self.command_tx.send(WorkerCommand::LoadFile(path)).is_ok()
    }
}

/// Receiver half of the profile-worker command channel.
pub struct ProfileCommandReceiver {
    command_rx: Receiver<WorkerCommand>,
}

/// Create the command channel shared by the plugin, editor and worker.
pub fn profile_worker_channel() -> (ProfileUpdateHandle, ProfileCommandReceiver) {
    let (command_tx, command_rx) = mpsc::channel();
    (
        ProfileUpdateHandle { command_tx },
        ProfileCommandReceiver { command_rx },
    )
}

/// Background thread that loads profiles and publishes compiled banks.
///
/// The thread owns the triple buffer's producer. The plugin's control thread
/// only sends requests and reads [`ProfileStatus`]; the audio thread only reads
/// the consumer side. The editor receives a snapshot built by this thread, so
/// it never compiles filters or reads profile files itself.
pub struct ProfileWorker {
    control: ProfileUpdateHandle,
    status: Arc<Mutex<ProfileStatus>>,
    handle: Option<JoinHandle<()>>,
}

impl ProfileWorker {
    /// Start the worker and immediately load the initial request.
    pub fn start(
        request: WorkerRequest,
        producer: Producer<BankSet>,
        control: ProfileUpdateHandle,
        commands: ProfileCommandReceiver,
        snapshot: Arc<Mutex<EditorSnapshot>>,
        params: Arc<PluginParams>,
        reload: Arc<std::sync::atomic::AtomicBool>,
    ) -> Self {
        let status = Arc::new(Mutex::new(ProfileStatus::initial(
            request.selection.clone(),
        )));
        let thread_status = Arc::clone(&status);
        let command_rx = commands.command_rx;

        let handle = thread::Builder::new()
            .name("nf-plugin-profile".to_string())
            .spawn(move || {
                worker_loop(
                    request,
                    producer,
                    &command_rx,
                    &thread_status,
                    &snapshot,
                    &params,
                    &reload,
                )
            })
            .ok();

        if handle.is_none() {
            // Spawning can only fail under severe resource exhaustion. Leave
            // the flat bank in place and report the failure through status.
            if let Ok(mut status) = status.lock() {
                status.state = ProfileRuntimeState::Error;
                status.detail =
                    "Could not start the profile loader thread; staying flat".to_string();
            }
        }

        Self {
            control,
            status,
            handle,
        }
    }

    /// Update the worker with a new selection or sample rate.
    ///
    /// Returns `false` when the worker thread is no longer running.
    pub fn update(&self, request: WorkerRequest) -> bool {
        self.control.update(request)
    }

    /// Shared status handle for the plugin.
    pub fn status(&self) -> Arc<Mutex<ProfileStatus>> {
        Arc::clone(&self.status)
    }

    /// Stop the worker and wait for the background thread. Control thread only.
    pub fn stop(&mut self) {
        let _ = self.control.command_tx.send(WorkerCommand::Shutdown);
        if let Some(handle) = self.handle.take() {
            let _ = handle.join();
        }
    }
}

impl Drop for ProfileWorker {
    fn drop(&mut self) {
        self.stop();
    }
}

fn worker_loop(
    initial: WorkerRequest,
    mut producer: Producer<BankSet>,
    command_rx: &Receiver<WorkerCommand>,
    status: &Arc<Mutex<ProfileStatus>>,
    snapshot: &Arc<Mutex<EditorSnapshot>>,
    params: &Arc<PluginParams>,
    reload: &Arc<std::sync::atomic::AtomicBool>,
) {
    use std::sync::atomic::Ordering;

    let mut runtime = ProfileRuntime::new(initial.selection.clone());
    let initial_sample_rate = initial.sample_rate;
    process_request(
        &mut runtime,
        initial.clone(),
        &mut producer,
        status,
        snapshot,
    );
    let mut current_request = Some(initial);

    let rebuild = |runtime: &mut ProfileRuntime,
                   current_request: &mut Option<WorkerRequest>,
                   producer: &mut Producer<BankSet>| {
        let Some(current) = current_request.as_ref() else {
            return;
        };
        let request = WorkerRequest {
            sample_rate: current.sample_rate,
            selection: params.profile_selection(),
            fallback_correction_json: params.correction_json_string(),
            profiles_dir: current.profiles_dir.clone(),
            target: params.target_settings(),
        };
        runtime.set_selection(request.selection.clone());
        process_request(runtime, request.clone(), producer, status, snapshot);
        *current_request = Some(request);
    };

    loop {
        match command_rx.recv_timeout(PROFILE_POLL_INTERVAL) {
            Ok(WorkerCommand::Load(request)) => {
                runtime.clear_file_error();
                runtime.set_selection(request.selection.clone());
                process_request(
                    &mut runtime,
                    request.clone(),
                    &mut producer,
                    status,
                    snapshot,
                );
                current_request = Some(request);
                reload.store(false, Ordering::Release);
            }
            Ok(WorkerCommand::LoadFile(path)) => {
                let sample_rate = current_request
                    .as_ref()
                    .map(|request| request.sample_rate)
                    .unwrap_or(initial_sample_rate);
                match read_correction_file(&path, sample_rate) {
                    Ok(json) => {
                        let file_name = path
                            .file_name()
                            .map(|name| name.to_string_lossy().into_owned())
                            .unwrap_or_else(|| path.display().to_string());
                        params.set_loaded_correction(&json, &file_name);
                        runtime.clear_file_error();
                        rebuild(&mut runtime, &mut current_request, &mut producer);
                        reload.store(false, Ordering::Release);
                    }
                    Err(error) => {
                        let file_name = path
                            .file_name()
                            .map(|name| name.to_string_lossy().into_owned())
                            .unwrap_or_else(|| path.display().to_string());
                        runtime.report_file_error(format!(
                            "Could not load correction file \"{file_name}\": {error}; keeping the last good correction"
                        ));
                        let current_status = runtime.status();
                        if let Ok(mut slot) = status.lock() {
                            *slot = current_status.clone();
                        }
                        if let Ok(mut slot) = snapshot.lock() {
                            slot.revision = current_status.revision;
                            slot.status = current_status;
                        }
                    }
                }
            }
            Ok(WorkerCommand::Reload) => {
                runtime.clear_file_error();
                rebuild(&mut runtime, &mut current_request, &mut producer);
                reload.store(false, Ordering::Release);
            }
            Ok(WorkerCommand::Shutdown) | Err(RecvTimeoutError::Disconnected) => break,
            Err(RecvTimeoutError::Timeout) => {
                if reload.swap(false, Ordering::AcqRel) {
                    rebuild(&mut runtime, &mut current_request, &mut producer);
                    continue;
                }
                // Only the desktop-backed modes need polling. Stored-correction
                // mode is driven exclusively by state loads and never polls, so
                // it cannot reset filter state while idle.
                if let Some(request) = &current_request {
                    if request.selection.mode != ProfileMode::StoredCorrection {
                        process_request(
                            &mut runtime,
                            request.clone(),
                            &mut producer,
                            status,
                            snapshot,
                        );
                    }
                }
            }
        }
    }
}

fn process_request(
    runtime: &mut ProfileRuntime,
    request: WorkerRequest,
    producer: &mut Producer<BankSet>,
    status: &Arc<Mutex<ProfileStatus>>,
    snapshot: &Arc<Mutex<EditorSnapshot>>,
) {
    let profiles_dir = request.profiles_dir.clone().or_else(desktop_profiles_dir);
    let profiles = profiles_dir
        .as_deref()
        .map(list_profiles)
        .unwrap_or_default();
    let load_dir = match request.selection.mode {
        ProfileMode::StoredCorrection => None,
        ProfileMode::FollowActiveDesktop | ProfileMode::Fixed => profiles_dir.as_deref(),
    };

    if let Some(banks) = runtime.refresh_with_target(
        request.sample_rate,
        &request.fallback_correction_json,
        load_dir,
        request.target,
    ) {
        let _recycled = producer.write(banks);
    }

    if let Ok(mut slot) = status.lock() {
        *slot = runtime.status();
    }
    if let Ok(mut slot) = snapshot.lock() {
        *slot = runtime.editor_snapshot(request.sample_rate, profiles, request.target);
    }
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::sync::atomic::{AtomicU64, Ordering};
    use std::time::{Duration, Instant};

    use crate::test_support::*;
    use nf_test_support::env_cases;
    use proptest::prelude::*;

    use nf_eq::{Channel, FilterKind, ParametricBand};
    use nf_profile::{
        Correction, HeadphoneCorrectionKind, LatencyMode, OutputBinding, Safety, TargetRef, Tone,
    };
    use nf_target::TargetPreset;
    use serde_json::json;

    use super::*;
    use crate::target::TargetMode;

    struct TempDir {
        path: PathBuf,
    }

    impl TempDir {
        fn new() -> Self {
            static COUNTER: AtomicU64 = AtomicU64::new(0);
            let unique = format!(
                "nf-plugin-profile-{}-{}",
                std::process::id(),
                COUNTER.fetch_add(1, Ordering::Relaxed)
            );
            let path = std::env::temp_dir().join(unique);
            fs::create_dir_all(&path).expect("create temp dir");
            Self { path }
        }

        fn path(&self) -> &Path {
            &self.path
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.path);
        }
    }

    fn profile(id: &str, name: &str) -> Profile {
        Profile {
            schema_version: nf_profile::SCHEMA_VERSION,
            kind: nf_profile::PROFILE_KIND.to_string(),
            id: id.to_string(),
            name: name.to_string(),
            output: OutputBinding::portable(48_000),
            correction: Correction::None,
            tone: Tone {
                target: TargetRef::with_params(
                    TargetPreset::Preference,
                    TargetPreset::Preference.params(),
                ),
                user_eq: GlobalEq::default(),
            },
            safety: Safety {
                headroom_db: 3.0,
                ..Safety::default()
            },
            latency_mode: LatencyMode::ZeroLatency,
            provenance: Vec::new(),
            extra: Default::default(),
        }
    }

    fn write_profile(dir: &Path, profile: &Profile) {
        profile
            .save(dir.join(format!("{}.json", profile.id)))
            .expect("save profile");
    }

    fn write_active(dir: &Path, id: &str) {
        fs::write(dir.join(ACTIVE_FILE), format!("{{\"id\":\"{id}\"}}\n")).expect("write active");
    }

    fn parametric_band() -> ParametricBand {
        ParametricBand {
            enabled: true,
            kind: FilterKind::Peaking,
            frequency_hz: 1_000.0,
            gain_db: -3.0,
            q: 1.0,
            channel: Channel::Both,
        }
    }

    #[test]
    fn follow_active_loads_the_desktop_profile() {
        let temp = TempDir::new();
        write_profile(temp.path(), &profile("studio", "Studio room"));
        write_active(temp.path(), "studio");

        let loaded = load_active_profile(temp.path()).expect("active profile loads");
        assert_eq!(loaded.id, "studio");
        assert_eq!(loaded.name, "Studio room");
        assert_eq!(loaded.designed_sample_rate, 48_000);
        assert!(!loaded.systemwide_correction);
    }

    #[test]
    fn fixed_id_loads_one_profile_without_active_json() {
        let temp = TempDir::new();
        write_profile(temp.path(), &profile("headphones", "My HD 600"));

        let loaded = load_profile_by_id(temp.path(), "headphones").expect("profile loads");
        assert_eq!(loaded.id, "headphones");
        assert_eq!(loaded.name, "My HD 600");
    }

    #[test]
    fn missing_or_invalid_profile_keeps_the_last_good_bank() {
        let temp = TempDir::new();
        write_profile(temp.path(), &profile("studio", "Studio room"));
        write_active(temp.path(), "studio");

        let mut runtime = ProfileRuntime::new(ProfileSelection {
            mode: ProfileMode::FollowActiveDesktop,
            profile_id: None,
        });
        let first = runtime.refresh(48_000, "{}", Some(temp.path()));
        assert!(first.is_some(), "the initial profile must compile");

        // Missing active.json: no bank, status still names the last good one.
        fs::remove_file(temp.path().join(ACTIVE_FILE)).expect("remove active");
        assert!(runtime.refresh(48_000, "{}", Some(temp.path())).is_none());
        let status = runtime.status();
        assert_eq!(status.state, ProfileRuntimeState::Error);
        assert_eq!(status.profile_name.as_deref(), Some("Studio room"));
        assert!(!status.detail.is_empty());

        // Active pointer to a corrupt document: still no panic and still the
        // previous profile remains the named last-good configuration.
        fs::write(temp.path().join("studio.json"), "not json").expect("corrupt profile");
        write_active(temp.path(), "studio");
        assert!(runtime.refresh(48_000, "{}", Some(temp.path())).is_none());
        assert_eq!(runtime.status().state, ProfileRuntimeState::Error);
        assert_eq!(
            runtime.status().profile_name.as_deref(),
            Some("Studio room")
        );
    }

    #[test]
    fn invalid_profile_ids_are_rejected_before_touching_paths() {
        for id in [
            "",
            "../escape",
            "a/b",
            "a\\b",
            "id with space",
            &"x".repeat(65),
        ] {
            assert!(validate_profile_id(id).is_err(), "`{id}` must be rejected");
        }
        assert!(validate_profile_id("studio-room_1").is_ok());
    }

    #[test]
    fn profile_selection_round_trips_and_rejects_bad_values() {
        let selection = ProfileSelection {
            mode: ProfileMode::Fixed,
            profile_id: Some("studio-room".to_string()),
        };
        let json = selection.to_json();
        assert_eq!(
            ProfileSelection::from_json(&json).expect("selection parses"),
            selection
        );

        let oversized = "x".repeat(MAX_PROFILE_SETTINGS_BYTES + 1);
        assert!(matches!(
            ProfileSelection::from_json(&oversized),
            Err(ProfileLoadError::TooLarge { .. })
        ));

        assert!(matches!(
            ProfileSelection::from_json(r#"{"mode":"fixed"}"#),
            Err(ProfileLoadError::MissingProfileId)
        ));
        assert!(matches!(
            ProfileSelection::from_json(r#"{"mode":"fixed","profileId":"../bad"}"#),
            Err(ProfileLoadError::InvalidProfileId(_))
        ));

        // A stale id on a non-fixed mode is dropped, not persisted.
        let mut selection =
            ProfileSelection::from_json(r#"{"mode":"followActiveDesktop","profileId":"old"}"#)
                .expect("selection parses");
        assert_eq!(selection.profile_id, None);
        selection.validate().expect("still valid");
    }

    #[test]
    fn storage_mode_stays_on_the_last_good_correction() {
        let json = crate::correction::default_correction_json();
        let mut runtime = ProfileRuntime::new(ProfileSelection::default());
        assert!(runtime.refresh(48_000, &json, None).is_some());
        assert!(runtime.refresh(48_000, "not json", None).is_none());
        assert_eq!(runtime.status().state, ProfileRuntimeState::Error);
    }

    #[test]
    fn a_file_load_error_keeps_the_last_good_bank_and_survives_polling() {
        let json = crate::correction::default_correction_json();
        let mut runtime = ProfileRuntime::new(ProfileSelection::default());
        assert!(runtime.refresh(48_000, &json, None).is_some());
        runtime.report_file_error("bad file at line 2 column 4".to_string());
        assert_eq!(runtime.status().state, ProfileRuntimeState::Error);
        assert_eq!(runtime.status().detail, "bad file at line 2 column 4");

        // A later refresh still builds the last good correction, but the
        // latched error stays visible until a command clears it.
        assert!(runtime.refresh(48_000, &json, None).is_some());
        assert_eq!(runtime.status().state, ProfileRuntimeState::Error);
        assert_eq!(runtime.status().detail, "bad file at line 2 column 4");

        runtime.clear_file_error();
        assert_eq!(
            runtime.status().state,
            ProfileRuntimeState::StoredCorrection
        );
    }

    #[test]
    fn correction_file_reader_caps_size_and_reports_parser_position() {
        let temp = TempDir::new();
        let valid = temp.path().join("valid.json");
        let eq = GlobalEq {
            preamp_db: -3.0,
            ..GlobalEq::default()
        };
        let text = serde_json::to_string(&eq).expect("serialise");
        fs::write(&valid, &text).expect("write valid file");
        assert_eq!(
            read_correction_file(&valid, 48_000).expect("valid correction loads"),
            text
        );

        let bad = temp.path().join("bad.json");
        fs::write(&bad, "{\n  \"enabled\": true,\n  broken\n").expect("write bad file");
        let error = read_correction_file(&bad, 48_000).expect_err("bad JSON must fail");
        assert!(error.contains("line 3"), "{error}");
        assert!(error.contains("column"), "{error}");

        let huge = temp.path().join("huge.json");
        fs::write(&huge, vec![b' '; MAX_CORRECTION_FILE_BYTES + 1]).expect("write huge file");
        let error = read_correction_file(&huge, 48_000).expect_err("oversized file must fail");
        assert!(error.contains("1048576"), "{error}");
    }

    #[test]
    fn compose_splits_correction_and_tone_stages() {
        let mut selected = profile("merge", "Merge");
        selected.correction = Correction::Headphone(nf_profile::HeadphoneCorrection {
            model_name: "Test".to_string(),
            source: "user.txt".to_string(),
            file_sha256: "a".repeat(64),
            kind: HeadphoneCorrectionKind::Parametric,
            bands: vec![parametric_band()],
            points: Vec::new(),
            preamp_db: -2.0,
        });
        selected.safety.headroom_db = 3.0;
        selected.tone.user_eq.preamp_db = -1.0;
        selected.tone.user_eq.graphic.bands_db[0] = 2.0;

        // The headphone correction, including its own preamp, belongs to the
        // dedicated correction stage.
        let correction = CorrectionSettings::from_profile(&selected).expect("correction settings");
        assert_eq!(correction.bands.len(), 1);
        assert_eq!(correction.bands[0].gain_db, -3.0);
        assert!((correction.preamp_db - -2.0).abs() < 1e-4);

        // The tone stage carries the target, user EQ and safety headroom only.
        let (tone, notes) = compose_profile_tone(&selected).expect("composition succeeds");
        assert!(notes.is_empty());
        assert!(tone.parametric.bands.is_empty());
        // -1 (user EQ) - 3 (safety headroom)
        assert!((tone.preamp_db - -4.0).abs() < 1e-4);
        // The target's bass shelf plus the user's +2 dB on the lowest band.
        assert!(tone.graphic.bands_db[0] > 2.0);
        tone.validate().expect("composed tone EQ is valid");
    }

    /// A representative graphic (GraphicEQ-style) headphone curve with a steep
    /// low end, a presence bump and a treble roll-off.
    fn representative_graphic_profile(id: &str) -> Profile {
        let mut selected = profile(id, "Graphic parity");
        selected.correction = Correction::Headphone(nf_profile::HeadphoneCorrection {
            model_name: "Parity".to_string(),
            source: "parity.txt".to_string(),
            file_sha256: "b".repeat(64),
            kind: HeadphoneCorrectionKind::Graphic,
            bands: Vec::new(),
            points: [
                (20.0, -6.0),
                (50.0, -4.0),
                (100.0, -2.0),
                (200.0, 0.0),
                (500.0, 1.0),
                (1_000.0, 0.0),
                (2_000.0, -1.0),
                (4_000.0, -2.0),
                (8_000.0, -3.0),
                (16_000.0, -4.0),
                (20_000.0, -5.0),
            ]
            .into_iter()
            .map(|(hz, db)| nf_profile::ResponsePoint { hz, db })
            .collect(),
            preamp_db: -1.5,
        });
        // Correction only: the target and user EQ are a separate stage. The
        // desktop side has no tone stage, so the safety headroom that the tone
        // stage would attenuate by is zero too.
        selected.tone.target = TargetRef::from_preset(TargetPreset::Flat);
        selected.tone.target.shape = Some(nf_target::TargetShape { ear_gain_db: 0.0 });
        selected.safety.headroom_db = 0.0;
        selected
    }

    /// The plugin loads a profile from disk and compiles its correction through
    /// `nf_correction`; the desktop compiles the same profile with
    /// `CorrectionBank::from_profile`. Both routes must give the same magnitude
    /// response within 0.01 dB from 20 Hz to 20 kHz at 44.1, 48 and 96 kHz.
    #[test]
    fn graphic_profile_plugin_and_desktop_responses_match() {
        let dir = TempDir::new();
        let selected = representative_graphic_profile("graphic-parity");
        write_profile(dir.path(), &selected);
        let loaded = load_profile_by_id(dir.path(), "graphic-parity").expect("plugin load");

        for sample_rate in [44_100_u32, 48_000, 96_000] {
            // The plugin's graphic correction is merged into its tone graphic
            // stage, so the plugin response is the correction stage plus the
            // tone stage. The target is flat here, so the tone adds nothing.
            let plugin = CorrectionCoreBank::from_settings_with_merged_graphic(
                sample_rate,
                &loaded.correction,
                loaded.correction_graphic_db,
            )
            .expect("plugin bank")
            .with_channel_delay_ms(loaded.channel_delay_ms)
            .expect("plugin delay");
            let plugin_tone = ToneBank::from_settings_with_correction(
                sample_rate,
                &loaded.tone_eq,
                &plugin.merged_graphic_db(),
            )
            .expect("plugin tone");
            let desktop =
                CorrectionCoreBank::from_profile(sample_rate, &selected).expect("desktop bank");

            let mut worst = 0.0_f32;
            let mut frequency = 20.0_f32;
            while frequency <= 20_000.0 {
                let plugin_db = plugin.response_db(frequency) + plugin_tone.response_db(frequency);
                let deviation = (plugin_db - desktop.response_db(frequency)).abs();
                worst = worst.max(deviation);
                frequency *= 1.005;
            }
            assert!(
                worst < 0.01,
                "{sample_rate} Hz: plugin and desktop differ by {worst:.5} dB"
            );
        }
    }

    #[test]
    fn graphic_correction_is_sampled_at_the_graphic_centres() {
        let mut selected = profile("graphic", "Graphic");
        selected.correction = Correction::Headphone(nf_profile::HeadphoneCorrection {
            model_name: "Test".to_string(),
            source: "user.txt".to_string(),
            file_sha256: "a".repeat(64),
            kind: HeadphoneCorrectionKind::Graphic,
            bands: Vec::new(),
            points: vec![
                nf_profile::ResponsePoint { hz: 20.0, db: -6.0 },
                nf_profile::ResponsePoint {
                    hz: 20_000.0,
                    db: -6.0,
                },
            ],
            preamp_db: 0.0,
        });
        // Remove the target contribution so this test only observes the
        // imported table.
        selected.tone.target = TargetRef::from_preset(TargetPreset::Flat);
        selected.tone.target.shape = Some(nf_target::TargetShape { ear_gain_db: 0.0 });

        let correction = CorrectionSettings::from_profile(&selected).expect("correction settings");
        assert_eq!(
            correction.source,
            nf_correction::CorrectionSource::Headphone
        );
        assert_eq!(correction.bands.len(), GRAPHIC_FREQUENCIES_HZ.len());
        for (band, frequency_hz) in correction.bands.iter().zip(GRAPHIC_FREQUENCIES_HZ.iter()) {
            let expected = if *frequency_hz >= 20.0 && *frequency_hz <= 20_000.0 {
                -6.0
            } else {
                0.0
            };
            assert!(
                (band.gain_db - expected).abs() < 1e-3,
                "band {frequency_hz} Hz: expected {expected}, got {}",
                band.gain_db
            );
        }
    }

    #[test]
    fn room_correction_is_routed_to_the_correction_stage() {
        let mut selected = profile("room", "Room");
        selected.correction = Correction::Room(nf_profile::RoomRef {
            channel_delay_ms: nf_profile::ChannelDelayMs {
                left: 1.0,
                right: 0.0,
            },
            profile_id: "rm_1".to_string(),
            path: "room/profile.json".to_string(),
            sha256: "b".repeat(64),
            bands: vec![
                nf_eq::ParametricBand {
                    channel: nf_eq::Channel::Left,
                    ..parametric_band()
                },
                nf_eq::ParametricBand {
                    channel: nf_eq::Channel::Right,
                    ..parametric_band()
                },
            ],
            preamp_db: -3.0,
            target: None,
            saved_targets: Vec::new(),
        });
        let correction = CorrectionSettings::from_profile(&selected).expect("room correction");
        assert_eq!(correction.source, nf_correction::CorrectionSource::Room);
        assert_eq!(correction.bands.len(), 2);
        assert_eq!(correction.bands[0].channel, nf_eq::Channel::Left);
        assert_eq!(correction.bands[1].channel, nf_eq::Channel::Right);
        assert_eq!(correction.preamp_db, -3.0);
        let bank = CorrectionCoreBank::from_profile(48_000, &selected).expect("bank");
        assert_eq!(bank.stage_count(), 2);
        let latency = bank.latency_samples();
        assert_eq!(latency, nf_correction::FRACTIONAL_DELAY_LATENCY_SAMPLES);
        let mut stage = nf_correction::CorrectionStage::with_bank(bank);
        let mut left = [0.0; 100];
        let mut right = [0.0; 100];
        left[0] = 1.0;
        right[0] = 1.0;
        stage.process_stereo(&mut left, &mut right, true);
        assert_eq!(left[0], 0.0);
        assert_eq!(right[0], 0.0);
        assert!(left.iter().any(|sample| *sample > 0.0));
        assert!(right[latency] > 0.0);
    }

    /// The pre-split composition, kept verbatim as a test oracle. It merged
    /// the headphone correction into the same `nf-eq` document as the target
    /// and user EQ and used one shared preamp.
    fn legacy_compose_profile_eq(profile: &Profile, target: Option<&TargetRef>) -> GlobalEq {
        let mut eq = GlobalEq::default();
        let mut preamp_db = 0.0_f64;
        if let Correction::Headphone(headphone) = &profile.correction {
            preamp_db += f64::from(headphone.preamp_db);
            match headphone.kind {
                HeadphoneCorrectionKind::Parametric => {
                    eq.parametric.bands.extend(headphone.bands.iter().cloned());
                }
                HeadphoneCorrectionKind::Graphic | HeadphoneCorrectionKind::Response => {
                    for (index, frequency_hz) in GRAPHIC_FREQUENCIES_HZ.iter().enumerate() {
                        if let Some(response_db) = headphone.point_response_db(*frequency_hz) {
                            eq.graphic.bands_db[index] += response_db;
                        }
                    }
                }
            }
        }
        if let Some(target) = target {
            apply_target_to_eq(&mut eq, target);
        }
        if profile.tone.user_eq.enabled {
            preamp_db += f64::from(profile.tone.user_eq.preamp_db);
            if profile.tone.user_eq.graphic.enabled {
                for (slot, source) in eq
                    .graphic
                    .bands_db
                    .iter_mut()
                    .zip(profile.tone.user_eq.graphic.bands_db.iter())
                {
                    *slot += source;
                }
            }
            if profile.tone.user_eq.parametric.enabled {
                eq.parametric
                    .bands
                    .extend(profile.tone.user_eq.parametric.bands.iter().cloned());
            }
        }
        preamp_db -= f64::from(profile.safety.headroom_db);
        finalize_eq(eq, preamp_db, Vec::new())
            .expect("the legacy oracle composes")
            .0
    }

    #[test]
    fn headphone_profile_output_matches_the_presplit_plugin_within_a_tenth_of_a_db() {
        use crate::processor::{MonitorProcessor, MonitorSettings};

        let mut selected = profile("legacy-headphone", "Legacy headphone");
        selected.correction = Correction::Headphone(nf_profile::HeadphoneCorrection {
            model_name: "Legacy".to_string(),
            source: "user.txt".to_string(),
            file_sha256: "e".repeat(64),
            kind: HeadphoneCorrectionKind::Parametric,
            bands: vec![
                ParametricBand {
                    frequency_hz: 100.0,
                    gain_db: 4.0,
                    q: 1.0,
                    ..parametric_band()
                },
                ParametricBand {
                    frequency_hz: 1_500.0,
                    gain_db: -3.0,
                    q: 1.2,
                    ..parametric_band()
                },
                ParametricBand {
                    frequency_hz: 8_000.0,
                    gain_db: 2.0,
                    q: 0.7,
                    ..parametric_band()
                },
            ],
            points: Vec::new(),
            preamp_db: -4.0,
        });
        selected.tone.user_eq.preamp_db = -1.0;
        selected.tone.user_eq.graphic.bands_db[3] = 1.5;
        selected.safety.headroom_db = 2.0;

        let target = TargetSettings::default();
        let selected_target = target.resolved(Some(&selected.tone.target));
        let (tone_eq, _) = compose_tone_eq(&selected, selected_target.as_ref()).expect("tone eq");
        let correction_settings =
            CorrectionSettings::from_profile(&selected).expect("correction settings");
        let old_eq = legacy_compose_profile_eq(&selected, selected_target.as_ref());

        let old_bank = ToneBank::from_settings(48_000, &old_eq).expect("old bank");
        let new_correction = CorrectionCoreBank::from_settings(48_000, &correction_settings)
            .expect("new correction");
        let new_tone = ToneBank::from_settings(48_000, &tone_eq).expect("new tone");

        // Magnitude response at the editor graph frequencies must stay within
        // 0.1 dB of the pre-split chain.
        for frequency in crate::snapshot::graph_frequencies() {
            let old_db = old_bank.response_db(frequency);
            let new_db = new_correction.response_db(frequency) + new_tone.response_db(frequency);
            assert!(
                (old_db - new_db).abs() < 0.1,
                "{frequency} Hz: old {old_db} dB, new {new_db} dB"
            );
        }

        // And the actual output of both chains on the same signal must match
        // in level within 0.1 dB.
        let frames = 8_192;
        let mut signal_l = vec![0.0_f32; frames];
        let mut signal_r = vec![0.0_f32; frames];
        for frame in 0..frames {
            let t = frame as f32 / 48_000.0;
            signal_l[frame] = 0.08 * (2.0 * std::f32::consts::PI * 197.0 * t).sin()
                + 0.04 * (2.0 * std::f32::consts::PI * 3_100.0 * t).sin();
            signal_r[frame] = 0.07 * (2.0 * std::f32::consts::PI * 311.0 * t).sin()
                + 0.03 * (2.0 * std::f32::consts::PI * 7_300.0 * t).sin();
        }

        let mut old_l = signal_l.clone();
        let mut old_r = signal_r.clone();
        let mut old_processor = MonitorProcessor::new(48_000);
        old_processor.set_banks(BankSet::new(
            CorrectionCoreBank::flat(48_000),
            old_bank,
            true,
        ));
        old_processor.process_block(&mut old_l, &mut old_r, &MonitorSettings::default());

        let mut new_l = signal_l;
        let mut new_r = signal_r;
        let mut new_processor = MonitorProcessor::new(48_000);
        new_processor.set_banks(BankSet::new(new_correction, new_tone, false));
        new_processor.process_block(&mut new_l, &mut new_r, &MonitorSettings::default());

        let rms = |samples: &[f32]| {
            (samples.iter().map(|sample| sample * sample).sum::<f32>() / samples.len() as f32)
                .sqrt()
        };
        // Skip the initial bank crossfade from the processor's flat start.
        let settled = 1_024..frames;
        let old_rms = rms(&old_l[settled.clone()]);
        let new_rms = rms(&new_l[settled.clone()]);
        let level_db = 20.0 * (new_rms / old_rms).log10();
        assert!(
            level_db.abs() < 0.1,
            "level difference {level_db} dB (old {old_rms}, new {new_rms})"
        );
        let difference_rms = rms(&old_l[settled.clone()]
            .iter()
            .zip(new_l[settled].iter())
            .map(|(old, new)| old - new)
            .collect::<Vec<_>>());
        assert!(
            difference_rms <= old_rms * 0.01,
            "sample difference {difference_rms} vs old RMS {old_rms}"
        );
    }

    #[test]
    fn room_profile_loads_through_the_runtime_without_rejection() {
        let temp = TempDir::new();
        let mut selected = profile("room-runtime", "Room runtime");
        selected.correction = Correction::Room(nf_profile::RoomRef {
            channel_delay_ms: Default::default(),
            profile_id: "rm_runtime".to_string(),
            path: "room/rm_runtime/profile.json".to_string(),
            sha256: "c".repeat(64),
            bands: vec![
                nf_eq::ParametricBand {
                    frequency_hz: 90.0,
                    gain_db: -4.0,
                    channel: nf_eq::Channel::Both,
                    ..parametric_band()
                },
                nf_eq::ParametricBand {
                    frequency_hz: 400.0,
                    gain_db: 2.0,
                    channel: nf_eq::Channel::Left,
                    ..parametric_band()
                },
            ],
            preamp_db: -2.0,
            target: None,
            saved_targets: Vec::new(),
        });
        write_profile(temp.path(), &selected);

        let mut runtime = ProfileRuntime::new(ProfileSelection {
            mode: ProfileMode::Fixed,
            profile_id: Some("room-runtime".to_string()),
        });
        let banks = runtime
            .refresh(48_000, "{}", Some(temp.path()))
            .expect("room profile is accepted");
        assert_eq!(banks.correction.stage_count(), 2);
        assert_eq!(
            banks.correction.source(),
            nf_correction::CorrectionSource::Room
        );
        assert!(!banks.full_chain_bypass);
        assert_eq!(runtime.status().state, ProfileRuntimeState::Loaded);
    }

    #[test]
    fn room_profile_in_profile_mode_does_not_apply_the_target_twice() {
        let temp = TempDir::new();
        let mut selected = profile("room-target", "Room target");
        selected.correction = Correction::Room(nf_profile::RoomRef {
            channel_delay_ms: Default::default(),
            profile_id: "rm_target".to_string(),
            path: "room/rm_target/profile.json".to_string(),
            sha256: "c".repeat(64),
            bands: vec![
                nf_eq::ParametricBand {
                    frequency_hz: 90.0,
                    gain_db: -4.0,
                    channel: nf_eq::Channel::Both,
                    ..parametric_band()
                },
                nf_eq::ParametricBand {
                    frequency_hz: 400.0,
                    gain_db: 2.0,
                    channel: nf_eq::Channel::Left,
                    ..parametric_band()
                },
            ],
            preamp_db: -2.0,
            target: None,
            saved_targets: Vec::new(),
        });
        selected.tone.target = TargetRef::from_preset(TargetPreset::Preference);
        write_profile(temp.path(), &selected);

        let profile_mode = load_profile_by_id(temp.path(), "room-target").expect("room profile");
        assert!(profile_mode.target.is_none());
        assert_eq!(profile_mode.tone_eq, profile_mode.tone_eq_without_target);

        let explicit = load_profile_by_id_with_target(
            temp.path(),
            "room-target",
            &TargetSettings {
                mode: TargetMode::Preference,
                ..TargetSettings::default()
            },
        )
        .expect("explicit target");
        assert!(explicit.target.is_some());
        assert_ne!(explicit.tone_eq, explicit.tone_eq_without_target);
    }

    #[test]
    fn active_pointer_reports_systemwide_correction() {
        let temp = TempDir::new();
        write_profile(temp.path(), &profile("studio", "Studio room"));
        fs::write(
            temp.path().join(ACTIVE_FILE),
            serde_json::to_string(&json!({
                "id": "studio",
                "systemwide": true,
                "outputDeviceUid": "AppleUSBAudioEngine:RME:Babyface"
            }))
            .expect("serialise pointer"),
        )
        .expect("write active");

        let loaded = load_active_profile(temp.path()).expect("active profile loads");
        assert!(loaded.systemwide_correction);

        let mut runtime = ProfileRuntime::new(ProfileSelection {
            mode: ProfileMode::FollowActiveDesktop,
            profile_id: None,
        });
        assert!(runtime.refresh(48_000, "{}", Some(temp.path())).is_some());
        assert!(runtime.status().systemwide_correction);
    }

    #[test]
    fn oversized_profile_document_is_rejected_before_parsing() {
        let temp = TempDir::new();
        let path = temp.path().join("huge.json");
        fs::write(&path, "x".repeat(MAX_PROFILE_JSON_BYTES + 1)).expect("write huge profile");
        assert!(matches!(
            load_profile_by_id(temp.path(), "huge"),
            Err(ProfileLoadError::TooLarge { .. })
        ));
    }

    #[test]
    fn profile_id_mismatch_is_rejected() {
        let temp = TempDir::new();
        write_profile(temp.path(), &profile("actual", "Actual"));
        fs::rename(
            temp.path().join("actual.json"),
            temp.path().join("requested.json"),
        )
        .expect("rename");
        assert!(matches!(
            load_profile_by_id(temp.path(), "requested"),
            Err(ProfileLoadError::IdMismatch { .. })
        ));
    }

    #[test]
    fn background_worker_publishes_a_loaded_profile() {
        let temp = TempDir::new();
        let mut selected = profile("worker", "Worker profile");
        selected.correction = Correction::Headphone(nf_profile::HeadphoneCorrection {
            model_name: "Test".to_string(),
            source: "user.txt".to_string(),
            file_sha256: "c".repeat(64),
            kind: HeadphoneCorrectionKind::Parametric,
            bands: vec![parametric_band()],
            points: Vec::new(),
            preamp_db: 0.0,
        });
        write_profile(temp.path(), &selected);
        write_active(temp.path(), "worker");

        let (producer, mut consumer) = nf_correction::triple_buffer(BankSet::flat(48_000));
        let (control, commands) = profile_worker_channel();
        let snapshot = Arc::new(Mutex::new(EditorSnapshot::for_sample_rate(48_000)));
        let mut worker = ProfileWorker::start(
            WorkerRequest {
                sample_rate: 48_000,
                selection: ProfileSelection {
                    mode: ProfileMode::FollowActiveDesktop,
                    profile_id: None,
                },
                fallback_correction_json: crate::correction::default_correction_json(),
                profiles_dir: Some(temp.path().to_path_buf()),
                target: TargetSettings::default(),
            },
            producer,
            control,
            commands,
            snapshot,
            Arc::new(PluginParams::default()),
            Arc::new(std::sync::atomic::AtomicBool::new(false)),
        );
        let status = worker.status();

        let deadline = Instant::now() + Duration::from_secs(5);
        loop {
            let current = status.lock().expect("status lock").clone();
            if current.state == ProfileRuntimeState::Loaded {
                assert_eq!(current.profile_name.as_deref(), Some("Worker profile"));
                break;
            }
            assert!(
                Instant::now() < deadline,
                "worker did not load the profile in time: {current:?}"
            );
            thread::sleep(Duration::from_millis(5));
        }

        // The worker must have published the compiled bank, not just updated
        // status; a parametric band means one stage.
        let stage_count = consumer.read().correction.stage_count();
        assert!(
            stage_count > 0,
            "the worker must publish a compiled correction bank"
        );

        // Polling must not republish an unchanged profile: otherwise the audio
        // thread would reset its filter state every 300 ms.
        let first_build = consumer.read().build_id();
        thread::sleep(PROFILE_POLL_INTERVAL * 2 + Duration::from_millis(100));
        assert_eq!(
            consumer.read().build_id(),
            first_build,
            "an unchanged profile must not be republished by polling"
        );
        worker.stop();
    }

    #[test]
    fn background_worker_loads_a_correction_file_and_keeps_the_last_good_one() {
        let temp = TempDir::new();
        let good = temp.path().join("good.json");
        let eq = GlobalEq {
            preamp_db: -4.0,
            ..GlobalEq::default()
        };
        let good_text = serde_json::to_string(&eq).expect("serialise");
        fs::write(&good, &good_text).expect("write good file");
        let bad = temp.path().join("bad.json");
        fs::write(&bad, "{\n  \"enabled\": true,\n  broken\n").expect("write bad file");

        let (producer, mut consumer) = nf_correction::triple_buffer(BankSet::flat(48_000));
        let (control, commands) = profile_worker_channel();
        let editor_control = control.clone();
        let snapshot = Arc::new(Mutex::new(EditorSnapshot::for_sample_rate(48_000)));
        let params = Arc::new(PluginParams::default());
        let mut worker = ProfileWorker::start(
            WorkerRequest {
                sample_rate: 48_000,
                selection: ProfileSelection::default(),
                fallback_correction_json: crate::correction::default_correction_json(),
                profiles_dir: Some(temp.path().to_path_buf()),
                target: TargetSettings::default(),
            },
            producer,
            control,
            commands,
            Arc::clone(&snapshot),
            Arc::clone(&params),
            Arc::new(std::sync::atomic::AtomicBool::new(false)),
        );
        let status = worker.status();
        let deadline = Instant::now() + Duration::from_secs(5);
        loop {
            let current = status.lock().expect("status lock").clone();
            if current.state == ProfileRuntimeState::StoredCorrection {
                break;
            }
            assert!(
                Instant::now() < deadline,
                "initial load timed out: {current:?}"
            );
            thread::sleep(Duration::from_millis(5));
        }

        assert!(editor_control.load_file(good.clone()));
        let expected_preamp = 10.0_f32.powf(-4.0 / 20.0);
        loop {
            let loaded = params.correction_file_name().as_deref() == Some("good.json");
            let preamp = consumer.read().tone.preamp_linear();
            if loaded && (preamp - expected_preamp).abs() < 1e-4 {
                break;
            }
            assert!(
                Instant::now() < deadline,
                "correction file load timed out: {loaded}, preamp {preamp}"
            );
            thread::sleep(Duration::from_millis(5));
        }
        assert_eq!(params.correction_json_string(), good_text);
        assert_eq!(
            params.profile_selection().mode,
            ProfileMode::StoredCorrection
        );

        // A broken file must not replace the last good correction; the red
        // notice gets the parser's line and column.
        let deadline = Instant::now() + Duration::from_secs(5);
        assert!(editor_control.load_file(bad));
        loop {
            let current = snapshot.lock().expect("snapshot lock").status.clone();
            if current.state == ProfileRuntimeState::Error {
                assert!(current.detail.contains("Could not load correction file"));
                assert!(current.detail.contains("line 3"), "{}", current.detail);
                assert!(current.detail.contains("column"), "{}", current.detail);
                break;
            }
            assert!(
                Instant::now() < deadline,
                "error status timed out: {current:?}"
            );
            thread::sleep(Duration::from_millis(5));
        }
        assert_eq!(params.correction_file_name().as_deref(), Some("good.json"));
        assert_eq!(params.correction_json_string(), good_text);
        let preamp = consumer.read().tone.preamp_linear();
        assert!(
            (preamp - expected_preamp).abs() < 1e-4,
            "last good bank changed: {preamp}"
        );
        worker.stop();
    }

    #[test]
    fn an_unchanged_profile_is_not_republished() {
        let temp = TempDir::new();
        write_profile(temp.path(), &profile("steady", "Steady"));
        write_active(temp.path(), "steady");

        let mut runtime = ProfileRuntime::new(ProfileSelection {
            mode: ProfileMode::FollowActiveDesktop,
            profile_id: None,
        });
        assert!(
            runtime.refresh(48_000, "{}", Some(temp.path())).is_some(),
            "the first load publishes a bank"
        );
        assert!(
            runtime.refresh(48_000, "{}", Some(temp.path())).is_none(),
            "polling an unchanged profile must not reset audio state"
        );
        assert_eq!(runtime.status().state, ProfileRuntimeState::Loaded);

        let mut changed = profile("steady", "Steady");
        changed.safety.headroom_db = 6.0;
        write_profile(temp.path(), &changed);
        assert!(
            runtime.refresh(48_000, "{}", Some(temp.path())).is_some(),
            "a changed profile is republished"
        );
    }

    #[test]
    fn sample_rate_mismatch_is_reported_but_still_loaded() {
        let temp = TempDir::new();
        let mut selected = profile("rate", "Rate");
        selected.output.sample_rate = 96_000;
        write_profile(temp.path(), &selected);

        let mut runtime = ProfileRuntime::new(ProfileSelection {
            mode: ProfileMode::Fixed,
            profile_id: Some("rate".to_string()),
        });
        assert!(runtime.refresh(48_000, "{}", Some(temp.path())).is_some());
        let status = runtime.status();
        assert_eq!(status.designed_sample_rate, Some(96_000));
        assert!(status.sample_rate_mismatch);
    }

    #[test]
    fn list_profiles_sorts_names_and_skips_active_and_invalid_documents() {
        let temp = TempDir::new();
        write_profile(temp.path(), &profile("b-profile", "Beta"));
        write_profile(temp.path(), &profile("a-profile", "Alpha"));
        write_active(temp.path(), "b-profile");
        fs::write(temp.path().join("broken.json"), "{ not json").expect("write invalid profile");
        fs::write(temp.path().join("notes.txt"), "ignored").expect("write non-json");

        let profiles = list_profiles(temp.path());
        assert_eq!(profiles.len(), 2);
        assert_eq!(profiles[0].name, "Alpha");
        assert_eq!(profiles[0].id, "a-profile");
        assert_eq!(profiles[1].name, "Beta");
    }

    #[test]
    fn target_override_replaces_the_profile_target_in_the_compiled_bank() {
        let temp = TempDir::new();
        let mut selected = profile("target", "Target");
        selected.tone.target = TargetRef::from_preset(TargetPreset::Flat);
        write_profile(temp.path(), &selected);

        let flat = load_profile_by_id(temp.path(), "target").expect("flat target profile");
        let preference = load_profile_by_id_with_target(
            temp.path(),
            "target",
            &TargetSettings {
                mode: TargetMode::Preference,
                ..TargetSettings::default()
            },
        )
        .expect("preference target profile");

        let flat_low = flat.tone_eq.graphic.bands_db[0];
        let preference_low = preference.tone_eq.graphic.bands_db[0];
        assert!(
            preference_low > flat_low + 1.0,
            "Preference should lift the low band above Flat ({preference_low} vs {flat_low})"
        );
        assert!(preference.target.is_some());
        assert_ne!(preference.tone_eq_without_target, preference.tone_eq);
    }

    #[test]
    fn runtime_snapshot_carries_the_curves_and_target_label() {
        let temp = TempDir::new();
        let mut selected = profile("snapshot", "Snapshot");
        selected.correction = Correction::Headphone(nf_profile::HeadphoneCorrection {
            model_name: "Test".to_string(),
            source: "user.txt".to_string(),
            file_sha256: "d".repeat(64),
            kind: HeadphoneCorrectionKind::Parametric,
            bands: vec![parametric_band()],
            points: Vec::new(),
            preamp_db: 0.0,
        });
        write_profile(temp.path(), &selected);

        let target = TargetSettings {
            mode: TargetMode::Custom,
            bass_db: 5.0,
            tilt_db_at_20k: -4.0,
            treble_db: 2.0,
        };
        let mut runtime = ProfileRuntime::new(ProfileSelection {
            mode: ProfileMode::Fixed,
            profile_id: Some("snapshot".to_string()),
        });
        assert!(runtime
            .refresh_with_target(48_000, "{}", Some(temp.path()), target)
            .is_some());
        let snapshot = runtime.editor_snapshot(48_000, vec![], target);
        assert_eq!(snapshot.target_label, "Custom");
        assert_eq!(snapshot.target_mode, TargetMode::Custom);
        assert_eq!(snapshot.correction_db.len(), crate::snapshot::GRAPH_POINTS);
        assert_eq!(snapshot.result_db.len(), crate::snapshot::GRAPH_POINTS);
        assert!(snapshot.target_db[0] > 1.0);
        assert!(snapshot.correction_db[0].abs() > 0.1);
    }

    #[test]
    fn fixed_mode_also_reads_the_systemwide_flag_from_active_json() {
        let temp = TempDir::new();
        write_profile(temp.path(), &profile("fixed", "Fixed"));
        write_profile(temp.path(), &profile("active-one", "Active"));
        fs::write(
            temp.path().join(ACTIVE_FILE),
            r#"{"id":"active-one","systemwide":true,"outputDeviceUid":"dev-1"}"#,
        )
        .expect("write active pointer");

        let mut runtime = ProfileRuntime::new(ProfileSelection {
            mode: ProfileMode::Fixed,
            profile_id: Some("fixed".to_string()),
        });
        assert!(runtime.refresh(48_000, "{}", Some(temp.path())).is_some());
        let status = runtime.status();
        assert!(status.systemwide_correction);
        assert_eq!(status.systemwide_device_uid.as_deref(), Some("dev-1"));
        assert_eq!(status.profile_id.as_deref(), Some("fixed"));
    }

    #[test]
    fn stored_correction_applies_an_explicit_target_but_profile_mode_does_not() {
        let mut eq = GlobalEq::default();
        eq.graphic.bands_db[0] = -6.0;
        let json = serde_json::to_string(&eq).expect("stored eq json");

        let mut runtime = ProfileRuntime::new(ProfileSelection::default());
        assert!(runtime
            .refresh_with_target(
                48_000,
                &json,
                None,
                TargetSettings {
                    mode: TargetMode::Profile,
                    ..TargetSettings::default()
                },
            )
            .is_some());
        let profile_mode = runtime.editor_snapshot(48_000, vec![], TargetSettings::default());
        assert!(profile_mode.target_db.iter().all(|value| *value == 0.0));

        let preference = TargetSettings {
            mode: TargetMode::Preference,
            ..TargetSettings::default()
        };
        assert!(runtime
            .refresh_with_target(48_000, &json, None, preference)
            .is_some());
        let with_target = runtime.editor_snapshot(48_000, vec![], preference);
        assert!(with_target.target_db[0] > 1.0);
        // The played result includes automatic headroom. A strong Preference
        // target overshoots 0 dBFS at the bass, so headroom pulls the result
        // curve back under 0 dB rather than letting it rise with the target.
        assert!(
            with_target.result_db.iter().all(|value| *value <= 0.01),
            "played result must stay at or below 0 dB with headroom on"
        );
    }

    #[cfg(unix)]
    #[test]
    fn desktop_profiles_dir_ignores_a_relative_xdg_data_home() {
        let base = |vars: &[(&str, &str)]| {
            xdg_data_home(|name| {
                vars.iter()
                    .find(|(key, _)| *key == name)
                    .map(|(_, value)| value.into())
            })
        };
        let home = ("HOME", "/home/ana");
        assert_eq!(
            base(&[("XDG_DATA_HOME", "/data"), home]).as_deref(),
            Some(Path::new("/data"))
        );
        assert_eq!(
            base(&[("XDG_DATA_HOME", "data"), home]).as_deref(),
            Some(Path::new("/home/ana/.local/share"))
        );
        assert_eq!(base(&[("XDG_DATA_HOME", "data")]).as_deref(), None);
        assert_eq!(base(&[]).as_deref(), None);
    }

    fn valid_selection_json() -> String {
        serde_json::to_string(&ProfileSelection {
            mode: ProfileMode::Fixed,
            profile_id: Some("prf_studio".to_string()),
        })
        .expect("selection JSON")
    }

    proptest! {
        #![proptest_config(ProptestConfig { cases: env_cases(64), ..ProptestConfig::default() })]

        #[test]
        fn selection_from_json_never_panics_on_arbitrary_bytes(bytes in prop::collection::vec(any::<u8>(), 0..300)) {
            let text = String::from_utf8_lossy(&bytes);
            let _ = ProfileSelection::from_json(&text);
        }

        #[test]
        fn selection_from_json_never_panics_on_mutated_sample(text in mutated_text(valid_selection_json())) {
            let _ = ProfileSelection::from_json(&text);
        }
    }
}
