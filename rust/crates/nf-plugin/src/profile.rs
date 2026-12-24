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
//!   active.json        # what the output that plays uses
//! ```
//!
//! ```json
//! { "id": "studio-room", "target": { "preset": "flat" } }
//! ```
//!
//! `target` is the Target set in the app for that output, as a `TargetRef`. It
//! plays while the plugin follows the app, in place of the target stored in the
//! profile, and never on a room profile. A missing or damaged `target` is left
//! out and the profile plays alone.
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
//! { "id": "studio-room", "target": { "preset": "flat" }, "systemwide": true, "outputDeviceUid": "..." }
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
//!   stage, before the plugin's target/EQ stage.
//! * Parametric headphone corrections map directly to correction parametric
//!   bands. Graphic/response headphone corrections are sampled at the ten
//!   `nf-eq` graphic centres (31 Hz…16 kHz); outside the imported range the
//!   response is left at 0 dB, matching `nf-profile`'s "never extrapolate" rule.
//! * The preference target is fitted to the same ten graphic bands by sampling
//!   `nf-target`'s response. This is an approximate 10-band fit, not a
//!   parametric reconstruction of the target stages.
//! * The user's EQ is not part of a profile. The desktop keeps it with the
//!   output, so the plugin never plays it.
//! * `safety.headroomDb` is not played, as on the desktop: it repeats a cut that
//!   the correction's preamp and the automatic headroom already make.
//! * A stored correction document contains the whole chain, so it is published
//!   as a single EQ bank and the correction stage stays flat.
#![allow(clippy::wildcard_imports)]

use std::io;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::Duration;

use nf_correction::{
    CorrectionBank as CorrectionCoreBank, CorrectionSettings, CorrectionSource, Producer,
};
use nf_eq::{
    GlobalEq, GRAPHIC_BAND_COUNT, GRAPHIC_FREQUENCIES_HZ, MAX_GRAPHIC_GAIN_DB, MAX_PREAMP_DB,
    MIN_PREAMP_DB,
};
use nf_profile::{Profile, TargetRef};
use serde::{Deserialize, Deserializer, Serialize};

use crate::correction::parse_correction_json;
use crate::params::PluginParams;
use crate::processor::{BankSet, EqBank};
use crate::snapshot::{graph_frequencies, EditorSnapshot};
use crate::target::TargetSettings;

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
mod discovery;
mod load;
mod preview;
mod runtime;
mod types;
mod worker;

pub(crate) use discovery::*;
pub(crate) use load::*;
pub(crate) use preview::*;
pub(crate) use runtime::*;
pub use types::*;
pub(crate) use worker::*;

#[cfg(test)]
mod tests;
