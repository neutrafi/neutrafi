//! Dev-only test helpers shared by the Neutrafi crates.
//!
//! Depend on this crate only under `[dev-dependencies]`. `nf-remote-proto` is
//! MIT OR Apache-2.0 and may not depend on an AGPL crate, so it keeps its own
//! copy of these helpers.

/// Case count for a proptest block: the `PROPTEST_CASES` environment variable
/// when it parses, otherwise `default`.
pub fn env_cases(default: u32) -> u32 {
    std::env::var("PROPTEST_CASES")
        .ok()
        .and_then(|value| value.parse().ok())
        .unwrap_or(default)
}
