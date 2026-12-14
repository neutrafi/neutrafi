//! Library surface for integration tests.
//!
//! The desktop binary keeps its Tauri commands in `main.rs`. The room-survey
//! state machine lives here so integration tests can exercise the real NFRP
//! server against an active survey without starting a GUI or an audio device.

pub mod live_tracking;
pub mod phone_level;
pub mod survey_ingest;
pub mod survey_link;
pub mod survey_session;

pub mod capture_store;
