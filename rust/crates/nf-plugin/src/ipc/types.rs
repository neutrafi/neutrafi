//! Snapshot and wire types shared by the client and the transports.
#![allow(clippy::wildcard_imports)]

use super::*;

/// Status published by the desktop endpoint.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct IpcStatus {
    /// The desktop plays a correction now, with its main switch on.
    pub systemwide_correction_active: bool,
    /// Active desktop profile, when the store has one.
    pub active_profile_id: Option<String>,
}

/// Last known connection and desktop status.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct IpcSnapshot {
    /// A handshake-validated connection is open.
    pub connected: bool,
    /// Most recent status message, if one has arrived.
    pub status: Option<IpcStatus>,
    /// Last connection or protocol error, for diagnostics.
    pub last_error: Option<String>,
    /// Why the desktop refused the last Disable. Kept while the systemwide
    /// correction it was meant to stop stays active.
    pub disable_error: Option<String>,
}

impl IpcSnapshot {
    /// Whether the desktop reports systemwide correction as active. A
    /// disconnected client has no opinion; the caller keeps the file fallback.
    pub fn systemwide_correction_active(&self) -> Option<bool> {
        if self.connected {
            self.status
                .as_ref()
                .map(|status| status.systemwide_correction_active)
        } else {
            None
        }
    }
}

#[derive(Debug, Serialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub(super) enum ClientMessage {
    Hello { version: u32 },
    Status,
    Subscribe,
    DisableSystemwideCorrection,
}

#[derive(Debug, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub(super) enum ServerMessage {
    Hello {
        version: u32,
        protocol: String,
    },
    Status {
        #[serde(flatten)]
        status: IpcStatus,
    },
    DisableSystemwideCorrection {
        ok: bool,
        #[serde(flatten)]
        status: IpcStatus,
    },
    Error {
        code: String,
        message: String,
    },
}

pub(super) enum ClientCommand {
    DisableSystemwide,
    Stop,
}
