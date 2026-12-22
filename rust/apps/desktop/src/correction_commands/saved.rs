//! The sound of the last run: the main switch, the EQ and the library entry it
//! came from. Kept in one file in the app data folder, so a restart or a crash
//! brings back what was heard, unsaved edits included.

use super::CorrectionControl;
use crate::config::write_atomic;
use nf_eq::GlobalEq;
use serde::{Deserialize, Serialize};
use std::path::PathBuf;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

/// Edits closer together than this share one write, so a drag is not a write
/// per step.
const WRITE_DELAY: Duration = Duration::from_millis(300);

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub(super) struct SavedSound {
    /// The main switch.
    pub(super) on: bool,
    pub(super) eq: GlobalEq,
    /// Library entry the EQ was loaded from or last saved to.
    pub(super) eq_entry: Option<String>,
}

impl Default for SavedSound {
    fn default() -> Self {
        Self {
            on: true,
            eq: GlobalEq::default(),
            eq_entry: None,
        }
    }
}

/// Writes the newest [`SavedSound`] a moment after it changed.
#[derive(Clone)]
pub struct SoundStore(Arc<Inner>);

struct Inner {
    path: PathBuf,
    queue: Mutex<Queue>,
    /// One writer at a time, so an older state never lands on a newer one.
    writing: Mutex<()>,
}

#[derive(Default)]
struct Queue {
    unwritten: Option<SavedSound>,
    writer_waits: bool,
}

/// Nothing panics while these locks are held half-changed.
fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

impl SoundStore {
    pub fn new(path: PathBuf) -> Self {
        Self(Arc::new(Inner {
            path,
            queue: Mutex::default(),
            writing: Mutex::default(),
        }))
    }

    /// The saved sound. A file that is missing or cannot be used gives a flat
    /// EQ with the switch on, as on a fresh install.
    pub(super) fn load(&self) -> SavedSound {
        let path = self.0.path.display();
        let text = match std::fs::read_to_string(&self.0.path) {
            Ok(text) => text,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                tracing::info!("No saved EQ yet, so the EQ starts flat.");
                return SavedSound::default();
            }
            Err(error) => {
                tracing::warn!("Could not read {path}, so the EQ starts flat: {error}");
                return SavedSound::default();
            }
        };
        let saved: SavedSound = match serde_json::from_str(&text) {
            Ok(saved) => saved,
            Err(error) => {
                tracing::warn!("{path} is damaged, so the EQ starts flat: {error}");
                return SavedSound::default();
            }
        };
        if let Err(error) = saved.eq.validate() {
            tracing::warn!("The EQ in {path} is not valid, so the EQ starts flat: {error}");
            return SavedSound {
                on: saved.on,
                ..SavedSound::default()
            };
        }
        saved
    }

    /// Queue `sound` for the next write. Never waits for the disk.
    pub(super) fn save(&self, sound: SavedSound) {
        let mut queue = lock(&self.0.queue);
        queue.unwritten = Some(sound);
        if std::mem::replace(&mut queue.writer_waits, true) {
            return;
        }
        drop(queue);
        let store = self.clone();
        let writer = std::thread::Builder::new()
            .name("nf-save-sound".to_string())
            .spawn(move || {
                std::thread::sleep(WRITE_DELAY);
                store.flush();
            });
        if writer.is_err() {
            self.flush();
        }
    }

    /// Write what is queued now. The app calls this once more when it quits.
    pub fn flush(&self) {
        let _one = lock(&self.0.writing);
        let sound = {
            let mut queue = lock(&self.0.queue);
            queue.writer_waits = false;
            queue.unwritten.take()
        };
        let Some(sound) = sound else { return };
        let written = serde_json::to_string_pretty(&sound)
            .map_err(std::io::Error::other)
            .and_then(|text| write_atomic(&self.0.path, &text));
        if let Err(error) = written {
            tracing::warn!("Could not save the EQ and the Correction switch: {error}");
            // The next change or the quit tries again.
            lock(&self.0.queue).unwritten.get_or_insert(sound);
        }
    }
}

impl CorrectionControl {
    /// Bring back the sound of the last run, and keep it saved from now on.
    pub fn restore(&mut self, store: SoundStore) {
        let saved = store.load();
        self.settings.enabled = saved.on;
        self.eq = saved.eq;
        self.eq_entry = saved.eq_entry;
        self.refresh_headroom();
        self.store = Some(store);
    }

    /// Save the switch and the EQ as they are now. A control without a store
    /// (the self-check's, the tests') saves nothing.
    pub(super) fn remember(&self) {
        if let Some(store) = &self.store {
            store.save(SavedSound {
                on: self.settings.enabled,
                eq: self.eq.clone(),
                eq_entry: self.eq_entry.clone(),
            });
        }
    }

    /// Write a change that is still waiting. Called when the app quits.
    pub fn flush_saved(&self) {
        if let Some(store) = &self.store {
            store.flush();
        }
    }

    /// The user's EQ, as the editor shows it.
    pub fn eq(&self) -> &GlobalEq {
        &self.eq
    }

    /// Library entry the EQ was loaded from or last saved to.
    pub fn eq_entry(&self) -> Option<&str> {
        self.eq_entry.as_deref()
    }

    /// Change the EQ the app plays. The caller has validated it. Ends an
    /// audition, because an edit is always heard.
    pub fn set_eq(&mut self, eq: GlobalEq) {
        self.eq = eq;
        self.audition = None;
        self.play_eq();
        self.remember();
    }

    /// Record which library entry the EQ belongs to; `None` when it has none.
    pub fn set_eq_entry(&mut self, entry: Option<String>) {
        self.eq_entry = entry;
        self.remember();
    }

    /// Play another EQ in place of the user's, or the user's again with `None`.
    /// The editor and the saved EQ stay as they are.
    pub fn set_audition(&mut self, eq: Option<GlobalEq>) {
        self.audition = eq;
        self.play_eq();
    }

    /// Hand the EQ and the headroom it needs to the live chain.
    fn play_eq(&mut self) {
        self.sync_live_rate();
        self.refresh_headroom();
    }

    /// The EQ the live chain plays.
    pub(super) fn played_eq(&self) -> &GlobalEq {
        self.audition.as_ref().unwrap_or(&self.eq)
    }
}

#[cfg(test)]
mod tests;
