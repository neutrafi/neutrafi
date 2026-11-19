//! Desktop-profile loading for Neutrafi Monitor Correction.
//!
//! The plugin can apply the profile that the desktop app is currently using.
//! Everything in this module runs on a background worker thread; the audio
//! thread only ever receives an already compiled [`CorrectionBank`] through the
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
//! `rust/apps/desktop/tauri.conf.json` (`org.neutrafi.eq`), suffixed with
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
//! **Disable systemwide** action (BRIEF §1a, DECISIONS #16). CLAP exposes no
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
//! * Parametric headphone corrections map directly to `nf-eq` parametric bands.
//! * Graphic/response headphone corrections are sampled at the ten `nf-eq`
//!   graphic centres (31 Hz…16 kHz); outside the imported range the response is
//!   left at 0 dB, matching `nf-profile`'s "never extrapolate" rule.
//! * The preference target is fitted to the same ten graphic bands by sampling
//!   `nf-target`'s response. This is an approximate 10-band fit, not a
//!   parametric reconstruction of the target stages.
//! * The user EQ is merged in after the correction. Its parametric bands share
//!   the 16-band budget with a parametric headphone correction; bands that do
//!   not fit are dropped with a note in the status rather than failing the
//!   whole profile.
//! * `safety.headroomDb` becomes attenuation in the compiled bank preamp.
//! * Room corrections are references to a separate document the plugin does not
//!   read yet, so they are rejected instead of applying only part of a profile.

use std::io;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::Duration;

use nf_eq::{
    GlobalEq, GRAPHIC_BAND_COUNT, GRAPHIC_FREQUENCIES_HZ, MAX_GRAPHIC_GAIN_DB,
    MAX_PARAMETRIC_BANDS, MAX_PREAMP_DB, MIN_PREAMP_DB,
};
use nf_profile::{Correction, HeadphoneCorrectionKind, Profile};
use serde::{Deserialize, Serialize};

use crate::correction::compile_correction_json;
use crate::processor::CorrectionBank;
use crate::triple::Producer;

/// File name of the active-profile pointer inside the profiles directory.
pub const ACTIVE_FILE: &str = "active.json";
/// Upper bound for the persisted profile selection JSON.
pub const MAX_PROFILE_SETTINGS_BYTES: usize = 4 * 1024;
/// Upper bound for one profile document before any parsing.
pub const MAX_PROFILE_JSON_BYTES: usize = 1024 * 1024;
/// Upper bound for `active.json`.
pub const MAX_ACTIVE_JSON_BYTES: usize = 16 * 1024;
/// Maximum profile id length accepted from plugin state or `active.json`.
pub const MAX_PROFILE_ID_LEN: usize = 64;
/// How often the worker re-reads the desktop pointer in follow/fixed mode.
/// The editor spec says profile changes appear within 300 ms.
const PROFILE_POLL_INTERVAL: Duration = Duration::from_millis(300);

/// The desktop app identifier from `rust/apps/desktop/tauri.conf.json`.
///
/// Keep this in sync when the app identifier changes; the plugin store path
/// depends on it.
pub const DESKTOP_APP_IDENTIFIER: &str = "org.neutrafi.eq";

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
/// nih-plug has no arbitrary host-visible text parameter, so this lives behind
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
    #[error("room correction is not supported by the plugin yet (profile `{0}`)")]
    UnsupportedRoomCorrection(String),
}

/// A profile that has been validated and converted to an `nf-eq` document.
#[derive(Debug, Clone)]
pub struct LoadedProfile {
    /// Stable profile id.
    pub id: String,
    /// User-visible name.
    pub name: String,
    /// Sample rate the profile was designed for.
    pub designed_sample_rate: u32,
    /// Fully composed correction, target and safety EQ.
    pub eq: GlobalEq,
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
        let base = std::env::var_os("XDG_DATA_HOME")
            .map(PathBuf::from)
            .or_else(|| {
                std::env::var_os("HOME").map(|home| PathBuf::from(home).join(".local/share"))
            })?;
        Some(base.join(DESKTOP_APP_IDENTIFIER).join("profiles"))
    }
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

/// Load the profile pointed at by `active.json`.
pub fn load_active_profile(profiles_dir: &Path) -> Result<LoadedProfile, ProfileLoadError> {
    let path = profiles_dir.join(ACTIVE_FILE);
    let text = read_capped(&path, MAX_ACTIVE_JSON_BYTES)?;
    let pointer: ActivePointer = match serde_json::from_str(&text) {
        Ok(pointer) => pointer,
        Err(error) => return Err(ProfileLoadError::Json(error)),
    };
    validate_profile_id(&pointer.id)?;

    let mut loaded = load_profile_by_id(profiles_dir, &pointer.id)?;
    loaded.systemwide_correction = pointer.systemwide_correction();
    loaded.systemwide_device_uid = pointer.systemwide_device_uid.clone();
    Ok(loaded)
}

/// Load one specific profile id from the store.
pub fn load_profile_by_id(
    profiles_dir: &Path,
    id: &str,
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

    let (eq, notes) = compose_profile_eq(&profile)?;
    Ok(LoadedProfile {
        id: profile.id,
        name: profile.name,
        designed_sample_rate: profile.output.sample_rate,
        eq,
        systemwide_correction: false,
        systemwide_device_uid: None,
        notes,
    })
}

/// Convert a validated profile into one `nf-eq` document.
///
/// This is deliberately deterministic and allocation-light: it runs once per
/// profile load on the background worker, never in `process()`.
pub fn compose_profile_eq(profile: &Profile) -> Result<(GlobalEq, Vec<String>), ProfileLoadError> {
    let mut eq = GlobalEq::default();
    let mut notes = Vec::new();
    let mut preamp_db = 0.0_f64;

    match &profile.correction {
        Correction::None => {}
        Correction::Room(_) => {
            return Err(ProfileLoadError::UnsupportedRoomCorrection(
                profile.id.clone(),
            ));
        }
        Correction::Headphone(headphone) => {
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
    }

    // Fit the preference target at the graphic centres. `nf-target` defines the
    // curve for 20 Hz…20 kHz and every graphic centre lies inside that range.
    for (index, frequency_hz) in GRAPHIC_FREQUENCIES_HZ.iter().enumerate() {
        let response_db = profile.tone.target.response_db(f64::from(*frequency_hz));
        if response_db.is_finite() {
            eq.graphic.bands_db[index] += response_db as f32;
        }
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

    let clamped_preamp = preamp_db.clamp(f64::from(MIN_PREAMP_DB), f64::from(MAX_PREAMP_DB));
    if (clamped_preamp - preamp_db).abs() > f64::EPSILON {
        notes.push(format!(
            "profile preamp {preamp_db:.1} dB was clamped to {clamped_preamp:.1} dB"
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
}

/// Synchronous loader state, separated from the thread so it can be tested
/// deterministically without sleeping or racing a worker.
pub struct ProfileRuntime {
    selection: ProfileSelection,
    status: ProfileStatus,
    last_good: Option<LoadedProfile>,
    revision: u64,
}

impl ProfileRuntime {
    /// Create a runtime for one selection.
    pub fn new(selection: ProfileSelection) -> Self {
        Self {
            status: ProfileStatus::initial(selection.clone()),
            selection,
            last_good: None,
            revision: 0,
        }
    }

    /// Replace the selection (for example after a plugin state load).
    pub fn set_selection(&mut self, selection: ProfileSelection) {
        self.selection = selection;
    }

    /// Current status.
    pub fn status(&self) -> ProfileStatus {
        self.status.clone()
    }

    /// Refresh the loaded bank.
    ///
    /// Returns `Some(bank)` when the new configuration is valid, and `None`
    /// when it is not. On failure the caller must keep publishing the previous
    /// bank; this function never returns a "flat" bank on error, so a missing
    /// or corrupt profile cannot silently change the sound.
    pub fn refresh(
        &mut self,
        sample_rate: u32,
        fallback_correction_json: &str,
        profiles_dir: Option<&Path>,
    ) -> Option<CorrectionBank> {
        self.revision += 1;

        match self.selection.mode {
            ProfileMode::StoredCorrection => {
                match compile_correction_json(sample_rate, fallback_correction_json) {
                    Ok(bank) => {
                        self.status = self.base_status(ProfileRuntimeState::StoredCorrection);
                        self.status.detail =
                            "Using the correction stored in the plugin state".to_string();
                        Some(bank)
                    }
                    Err(error) => {
                        self.status = self.base_status(ProfileRuntimeState::Error);
                        self.status.detail = format!(
                            "The stored correction is invalid ({error}); keeping the last good setting"
                        );
                        None
                    }
                }
            }
            ProfileMode::FollowActiveDesktop | ProfileMode::Fixed => {
                let Some(profiles_dir) = profiles_dir else {
                    return self.fail(ProfileLoadError::StoreMissing);
                };
                let result = match self.selection.mode {
                    ProfileMode::FollowActiveDesktop => load_active_profile(profiles_dir),
                    ProfileMode::Fixed => match self.selection.profile_id.as_deref() {
                        Some(id) => load_profile_by_id(profiles_dir, id),
                        None => Err(ProfileLoadError::MissingProfileId),
                    },
                    ProfileMode::StoredCorrection => unreachable!("matched above"),
                };

                match result {
                    Ok(loaded) => {
                        let bank = match CorrectionBank::from_settings(sample_rate, &loaded.eq) {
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

                        // Polling re-reads the same files every 300 ms. Only
                        // publish when the resulting correction actually
                        // changed, otherwise the audio thread would reset its
                        // filter state (and click) on every poll.
                        let unchanged = self.last_good.as_ref().is_some_and(|previous| {
                            previous.id == loaded.id
                                && previous.designed_sample_rate == loaded.designed_sample_rate
                                && previous.eq == loaded.eq
                        });
                        self.last_good = Some(loaded);
                        if unchanged {
                            None
                        } else {
                            Some(bank)
                        }
                    }
                    Err(error) => self.fail(error),
                }
            }
        }
    }

    fn fail(&mut self, error: ProfileLoadError) -> Option<CorrectionBank> {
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
    Shutdown,
}

/// Background thread that loads profiles and publishes compiled banks.
///
/// The thread owns the triple buffer's producer. The plugin's control thread
/// only sends requests and reads [`ProfileStatus`]; the audio thread only reads
/// the consumer side.
pub struct ProfileWorker {
    command_tx: Sender<WorkerCommand>,
    status: Arc<Mutex<ProfileStatus>>,
    handle: Option<JoinHandle<()>>,
}

impl ProfileWorker {
    /// Start the worker and immediately load the initial request.
    pub fn start(request: WorkerRequest, producer: Producer<CorrectionBank>) -> Self {
        let (command_tx, command_rx) = mpsc::channel();
        let status = Arc::new(Mutex::new(ProfileStatus::initial(
            request.selection.clone(),
        )));
        let thread_status = Arc::clone(&status);

        let handle = thread::Builder::new()
            .name("nf-plugin-profile".to_string())
            .spawn(move || worker_loop(request, producer, &command_rx, &thread_status))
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
            command_tx,
            status,
            handle,
        }
    }

    /// Update the worker with a new selection or sample rate.
    ///
    /// Returns `false` when the worker thread is no longer running.
    pub fn update(&self, request: WorkerRequest) -> bool {
        self.command_tx.send(WorkerCommand::Load(request)).is_ok()
    }

    /// Shared status handle for the plugin.
    pub fn status(&self) -> Arc<Mutex<ProfileStatus>> {
        Arc::clone(&self.status)
    }

    /// Stop the worker and wait for the background thread. Control thread only.
    pub fn stop(&mut self) {
        let _ = self.command_tx.send(WorkerCommand::Shutdown);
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
    mut producer: Producer<CorrectionBank>,
    command_rx: &Receiver<WorkerCommand>,
    status: &Arc<Mutex<ProfileStatus>>,
) {
    let mut runtime = ProfileRuntime::new(initial.selection.clone());
    process_request(&mut runtime, initial.clone(), &mut producer, status);
    let mut current_request = Some(initial);

    loop {
        match command_rx.recv_timeout(PROFILE_POLL_INTERVAL) {
            Ok(WorkerCommand::Load(request)) => {
                runtime.set_selection(request.selection.clone());
                process_request(&mut runtime, request.clone(), &mut producer, status);
                current_request = Some(request);
            }
            Ok(WorkerCommand::Shutdown) | Err(RecvTimeoutError::Disconnected) => break,
            Err(RecvTimeoutError::Timeout) => {
                // Only the desktop-backed modes need polling. Stored-correction
                // mode is driven exclusively by state loads and never polls, so
                // it cannot reset filter state while idle.
                if let Some(request) = &current_request {
                    if request.selection.mode != ProfileMode::StoredCorrection {
                        process_request(&mut runtime, request.clone(), &mut producer, status);
                    }
                }
            }
        }
    }
}

fn process_request(
    runtime: &mut ProfileRuntime,
    request: WorkerRequest,
    producer: &mut Producer<CorrectionBank>,
    status: &Arc<Mutex<ProfileStatus>>,
) {
    let profiles_dir = match request.selection.mode {
        ProfileMode::StoredCorrection => None,
        ProfileMode::FollowActiveDesktop | ProfileMode::Fixed => {
            request.profiles_dir.clone().or_else(desktop_profiles_dir)
        }
    };

    if let Some(bank) = runtime.refresh(
        request.sample_rate,
        &request.fallback_correction_json,
        profiles_dir.as_deref(),
    ) {
        let _recycled = producer.write(bank);
    }

    if let Ok(mut slot) = status.lock() {
        *slot = runtime.status();
    }
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::sync::atomic::{AtomicU64, Ordering};
    use std::time::{Duration, Instant};

    use nf_eq::{Channel, FilterKind, ParametricBand};
    use nf_profile::{LatencyMode, OutputBinding, Safety, TargetRef, Tone};
    use nf_target::TargetPreset;
    use serde_json::json;

    use super::*;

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
    fn compose_merges_correction_target_user_eq_and_headroom() {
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

        let (eq, notes) = compose_profile_eq(&selected).expect("composition succeeds");
        assert!(notes.is_empty());
        assert_eq!(eq.parametric.bands.len(), 1);
        assert_eq!(eq.parametric.bands[0].gain_db, -3.0);
        // -2 (correction) - 1 (user EQ) - 3 (safety headroom)
        assert!((eq.preamp_db - -6.0).abs() < 1e-4);
        // The target's bass shelf plus the user's +2 dB on the lowest band.
        assert!(eq.graphic.bands_db[0] > 2.0);
        eq.validate().expect("composed EQ is valid");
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

        let (eq, _) = compose_profile_eq(&selected).expect("composition succeeds");
        for (index, frequency_hz) in GRAPHIC_FREQUENCIES_HZ.iter().enumerate() {
            let expected = if *frequency_hz >= 20.0 && *frequency_hz <= 20_000.0 {
                -6.0
            } else {
                0.0
            };
            assert!(
                (eq.graphic.bands_db[index] - expected).abs() < 1e-3,
                "band {frequency_hz} Hz: expected {expected}, got {}",
                eq.graphic.bands_db[index]
            );
        }
    }

    #[test]
    fn room_correction_is_rejected_rather_than_partially_applied() {
        let mut selected = profile("room", "Room");
        selected.correction = Correction::Room(nf_profile::RoomRef {
            profile_id: "rm_1".to_string(),
            path: "room/profile.json".to_string(),
            sha256: "b".repeat(64),
            bands: Vec::new(),
            preamp_db: 0.0,
        });
        assert!(matches!(
            compose_profile_eq(&selected),
            Err(ProfileLoadError::UnsupportedRoomCorrection(_))
        ));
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

        let (producer, mut consumer) = crate::triple::triple_buffer(CorrectionBank::flat(48_000));
        let mut worker = ProfileWorker::start(
            WorkerRequest {
                sample_rate: 48_000,
                selection: ProfileSelection {
                    mode: ProfileMode::FollowActiveDesktop,
                    profile_id: None,
                },
                fallback_correction_json: crate::correction::default_correction_json(),
                profiles_dir: Some(temp.path().to_path_buf()),
            },
            producer,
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
        let stage_count = consumer.read().stage_count();
        assert!(stage_count > 0, "the worker must publish a compiled bank");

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
}
