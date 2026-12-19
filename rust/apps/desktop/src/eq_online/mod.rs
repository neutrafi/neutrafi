//! Opt-in online search for headphone EQ files. Nothing is fetched unless
//! `[eq] online_search` is on and the source is on [`ALLOWED_SOURCES`].
//! Fetched files go through the same parser as imported files.

mod cache;
pub mod commands;
mod search;
mod service;
#[cfg(test)]
mod tests;

pub use cache::Cache;
pub use search::Hit;
pub use service::{fetch_eq, search, HttpFetch, OnlineEq};

use serde::Serialize;

/// A web source of headphone EQ files.
#[derive(Debug, Clone, Copy)]
pub struct Source {
    pub id: &'static str,
    pub name: &'static str,
    pub homepage: &'static str,
    /// JSON array of `{ "name", "url" }`; each `url` is on the same origin.
    pub index_url: &'static str,
    pub licence_note: &'static str,
}

/// Sources whose owners gave written permission to share their measurements.
/// A source is added here only with that written permission on file. The
/// list stays empty until then, and online search stays off.
pub const ALLOWED_SOURCES: &[Source] = &[];

/// A source as the Settings and Import screens show it.
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct SourceInfo {
    pub id: String,
    pub name: String,
    pub homepage: String,
    pub licence_note: String,
    pub allowed: bool,
}

impl SourceInfo {
    pub fn of(source: &Source, allowed: bool) -> Self {
        Self {
            id: source.id.to_string(),
            name: source.name.to_string(),
            homepage: source.homepage.to_string(),
            licence_note: source.licence_note.to_string(),
            allowed,
        }
    }
}
