//! Local control endpoint between the plugin editor and the Neutrafi
//! desktop app.
//!
//! This client talks to a local Unix domain socket or Windows named pipe.
//! It never opens a network socket. All I/O happens on a dedicated background thread; the GUI
//! thread only reads a small snapshot and sends commands over a channel, and
//! the audio thread never touches this module.
//!
//! The protocol is documented in `docs/protocol/PLUGIN_IPC.md`. The desktop
//! endpoint is authoritative while connected: its `status` message replaces
//! the `active.json` polling heuristic for the double-correction warning.
#![allow(clippy::wildcard_imports)]

use std::io::{self, BufRead, BufReader, Read, Write};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};

#[cfg(windows)]
#[path = "ipc_windows.rs"]
// The server half (`listen`, `accept`) is used by the desktop app, which
// includes this file by path.
#[cfg_attr(not(test), allow(dead_code))]
mod windows_transport;

/// Protocol version understood by this client.
pub const PROTOCOL_VERSION: u32 = 1;
/// Environment override used by tests and by development builds.
pub const SOCKET_ENV: &str = "NEUTRAFI_PLUGIN_IPC";
const MAX_MESSAGE_BYTES: usize = 8 * 1024;
#[cfg(unix)]
const READ_TIMEOUT: Duration = Duration::from_millis(250);
const CONNECT_TIMEOUT: Duration = Duration::from_secs(2);
const MIN_BACKOFF: Duration = Duration::from_millis(250);
const MAX_BACKOFF: Duration = Duration::from_secs(4);
const KEEPALIVE: Duration = Duration::from_secs(3);
mod client;
mod socket;
mod types;
mod worker;

pub use client::*;
pub use socket::*;
pub use types::*;
use worker::*;

#[cfg(test)]
mod tests;
