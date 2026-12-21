//! Neutrafi's Windows audio processing object (APO): the correction effect
//! that Windows loads into `audiodg.exe` on each render output.
//!
//! The DLL follows the app. It reads the output's settings file and watches
//! the app's lock file on a worker thread, and plays the chain only while the
//! app runs. Everything here except the COM layer (`com`) builds and tests on
//! any platform; on other platforms the non-test build has no caller for the
//! Windows glue, so dead-code warnings are off there.
//!
//! The live `live\` folder is writable by every local user and this DLL runs as
//! LOCAL SERVICE: it never creates, truncates, renames or writes a file there.

// The library name is NeutrafiEffect: the installer expects NeutrafiEffect.dll.
#![allow(non_snake_case)]
#![cfg_attr(not(windows), allow(dead_code))]

mod format;
mod frames;
mod fsx;
mod liveness;
mod log;
mod paths;
mod render;
mod settings;
mod state;
mod supervisor;
mod worker;

pub use settings::{parse, SettingsError};

#[cfg(test)]
mod alloc_guard;
#[cfg(test)]
mod fixtures;

#[cfg(windows)]
mod com;

#[cfg(windows)]
pub use com::{DllCanUnloadNow, DllGetClassObject};
