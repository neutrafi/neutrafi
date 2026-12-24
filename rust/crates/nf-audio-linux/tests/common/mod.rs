//! Test harness: a private PipeWire and WirePlumber pair that the tests start
//! and stop themselves. It never touches the desktop's audio server.
#![allow(clippy::panic)] // harness helpers panic with the graph on failure
#![allow(dead_code)]

pub mod card;
pub mod client;
pub mod loopback;
pub mod meta;
pub mod pipe;
pub mod session;
