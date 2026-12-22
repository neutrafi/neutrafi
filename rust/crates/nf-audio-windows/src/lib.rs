//! Windows effect setup for Neutrafi.
//!
//! Neutrafi's Windows correction is an unsigned COM DLL that Windows loads into
//! `audiodg.exe` as an audio processing object (APO). This crate installs and
//! removes it. For each render output it backs up the FxProperties values,
//! writes the composite effect lists that point at Neutrafi, and restores the
//! backup on removal.
//!
//! Everything here is written against the [`host`] traits. [`fake`] implements
//! them in memory and every test uses it. The real Windows implementation is in
//! `native` and only compiles on Windows.

pub mod atomic;
pub mod backup;
pub mod effect;
pub mod error;
pub mod fake;
pub mod host;
pub mod ids;
pub mod measurement;
pub mod plan;
pub mod sddl;
pub mod state;
pub mod value;

#[cfg(windows)]
pub mod native;

pub use effect::{
    enhancements_off, enhancements_off_text, remove, render_text, setup, status, OutputStatus,
    RemoveReport, SetupOutput, SetupReport, StatusReport,
};
pub use error::{EffectError, Result};
pub use host::{Audio, DeviceState, Files, FolderKind, Host, Output, Registry};
pub use ids::EffectPaths;
pub use state::{parse_state, EffectState, SettingsStatus, StateError, MAX_STATE_BYTES};
