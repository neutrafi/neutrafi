//! Output fallback, priority order and return rules.
//!
//! The pure [`decide`] function chooses one action from device observations,
//! preferences and session state. The device watcher and user-choice paths feed
//! it, and [`Driver`] performs the side effects through the normal output path.

use crate::config::{FallbackPolicy, OutputsConfig, PriorityOutput};
use crate::device_commands::service;
use nf_devices::{DeviceEvent, DeviceService, Transport};
use std::sync::mpsc::Receiver;
use std::sync::{Mutex, MutexGuard, OnceLock};
use std::time::{Duration, Instant};
use tauri::{AppHandle, Emitter, Manager};

/// Tauri event carrying one plain-text output fallback notice.
pub const OUTPUT_NOTICE_EVENT: &str = "output://notice";
const FOLLOW_BACK_LIMIT: usize = 3;
const FOLLOW_BACK_WINDOW: Duration = Duration::from_secs(10);
const FOLLOW_BACK_STOPPED: &str =
    "The system keeps changing outputs. Neutrafi stopped switching back until you choose an output.";

mod decide;
pub use decide::*;

mod watcher;
pub use watcher::*;

mod service;
pub use service::*;

#[cfg(test)]
mod tests;
