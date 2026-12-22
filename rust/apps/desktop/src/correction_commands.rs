//! Dedicated Correction-stage control and Tauri commands.
//!
//! The desktop shell used to mirror `nf-room` designs into the user EQ because
//! `get_state`/`set_settings` only understood `GlobalEq`. The Correction stage
//! now has its own control surface:
//!
//! ```text
//! get_correction          -> source, bands, preamp/headroom, bypass state
//! correction_set_enabled  -> the main switch, never changed by a profile
//! correction_set_preview  -> play an unsaved design from the Listen step
//! correction_set_bypass   -> atomic hold-to-bypass, no recompile
//! outputs_sounds          -> correction, target and EQ of every output
//! ```
//!
//! Parameter updates use the lock-free triple buffer from `nf-correction`: the
//! UI/control thread compiles the new bank, the audio thread adopts it with a
//! fixed-size copy. Bypass is a single atomic load per block, so holding the
//! A/B key never blocks the audio callback.

use crate::check_commands::CheckControl;
use crate::profile_store::ProfileStore;
use crate::{AppState, CommandError};
use nf_correction::{
    triple_buffer, ChainHeadroom, CorrectionBank, CorrectionSettings, CorrectionSource,
    CorrectionStage, Producer,
};
use nf_eq::{EqEngine, GlobalEq};
use nf_profile::Profile;
use serde::Serialize;
use std::collections::BTreeMap;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::Arc;
use tauri::{AppHandle, Emitter, Manager, State};

/// Name of the main switch in the tray menu and the command line. The words of
/// the windows are in `rust/ui/src/lib/correctionStatus.ts`.
pub const SWITCH_NAME: &str = "Correction";

mod snapshot;
pub use snapshot::*;

mod control;
pub use control::*;

mod selftest;

mod routes;

mod sounds;
pub use sounds::OutputSound;

mod saved;
pub use saved::{OldSound, SoundStore};

mod commands;
pub use commands::*;

#[cfg(test)]
pub(crate) mod tests;
