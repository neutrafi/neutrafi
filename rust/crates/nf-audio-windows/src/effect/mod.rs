//! The effect's three operations on a `Host`: setup, remove and status.

mod folders;
mod journal;
mod register;
mod remove;
mod restore;
mod setup;
mod status;

pub use journal::Log;
pub use remove::{remove, RemoveReport};
pub use setup::{setup, SetupOutput, SetupReport};
pub use status::{
    enhancements_off, enhancements_off_text, render_text, status, OutputStatus, StatusReport,
};
