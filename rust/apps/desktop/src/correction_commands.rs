//! Dedicated Correction-stage control and Tauri commands.
//!
//! The desktop shell used to mirror `nf-room` designs into the user EQ because
//! `get_state`/`set_settings` only understood `GlobalEq`. The Correction stage
//! now has its own control surface:
//!
//! ```text
//! get_correction          -> source, bands, preamp/headroom, bypass state
//! set_correction          -> publish a new immutable CorrectionBank
//! correction_set_bypass   -> atomic hold-to-bypass, no recompile
//! correction_apply_profile-> load a profile's correction into the stage
//! ```
//!
//! Parameter updates use the lock-free triple buffer from `nf-correction`: the
//! UI/control thread compiles the new bank, the audio thread adopts it with a
//! fixed-size copy. Bypass is a single atomic load per block, so holding the
//! A/B key never blocks the audio callback.

use crate::check_commands::{CheckControl, CheckPacket};
use crate::profile_store::ProfileStore;
use crate::{AppState, CommandError};
use nf_correction::{
    chain_headroom, triple_buffer, ChainHeadroom, Consumer, CorrectionBank, CorrectionSettings,
    CorrectionStage, Producer,
};
use nf_eq::{EqEngine, GlobalEq};
use nf_profile::Profile;
use serde::Serialize;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::Arc;
use tauri::{AppHandle, Emitter, Manager, State};

mod snapshot;
pub use snapshot::*;

mod control;
pub use control::*;

mod commands;
pub use commands::*;

#[cfg(test)]
mod tests;
