//! `active.json`: what the plug-in follows. The format is documented in
//! `rust/crates/nf-plugin/README.md`.

use super::{validate_id, ProfileStore, StoreError, FLAT_ID};
use crate::config::write_atomic;
use nf_profile::TargetRef;
use serde::{Deserialize, Serialize};
use std::{fs, io};

/// File name of the active-profile pointer inside the profiles directory.
pub const ACTIVE_FILE: &str = "active.json";

#[derive(Serialize)]
struct ActivePointer<'a> {
    id: &'a str,
    target: &'a TargetRef,
}

#[derive(Deserialize)]
struct ActiveId {
    id: String,
}

impl ProfileStore {
    /// Tell the plug-in, through `active.json`, what the output that plays
    /// uses: the profile that holds its correction, or Flat with `None`, and
    /// its target. The outputs keep both in `sound.json`; this is a copy, and
    /// it is written only when it says something new.
    pub fn publish_active(&self, id: Option<&str>, target: &TargetRef) -> Result<(), StoreError> {
        self.ensure_root()?;
        if id.is_none() {
            self.ensure_flat()?;
        }
        let id = id.unwrap_or(FLAT_ID);
        validate_id(id)?;
        let mut text = serde_json::to_string_pretty(&ActivePointer { id, target })?;
        text.push('\n');
        let path = self.root.join(ACTIVE_FILE);
        if !fs::read_to_string(&path).is_ok_and(|told| told == text) {
            write_atomic(&path, &text)?;
        }
        Ok(())
    }

    /// The profile the pointer names. A missing or malformed pointer counts as
    /// none.
    pub fn active_id(&self) -> Result<Option<String>, StoreError> {
        match fs::read_to_string(self.root.join(ACTIVE_FILE)) {
            Ok(text) => Ok(serde_json::from_str::<ActiveId>(&text)
                .ok()
                .map(|pointer| pointer.id)),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
            Err(error) => Err(StoreError::Io(error)),
        }
    }
}
