//! The sound of the last run: the main switch, and for each output its
//! correction, its target and its EQ. Kept in one file in the app data folder,
//! so a restart or a crash brings back what was heard, unsaved edits included.

use super::{CorrectionControl, OutputSound};
use crate::config::write_atomic;
use crate::profile_store::ProfileStore;
use nf_eq::GlobalEq;
use nf_profile::{Correction, TargetRef};
use serde::de::DeserializeOwned;
use serde::Serialize;
use serde_json::Value;
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

/// Edits closer together than this share one write, so a drag is not a write
/// per step.
const WRITE_DELAY: Duration = Duration::from_millis(300);

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct SavedSound {
    /// The main switch, one for the whole app.
    pub(super) on: bool,
    /// By device uid, or group id. The empty key holds what was set while no
    /// output was known.
    pub(super) outputs: BTreeMap<String, OutputSound>,
}

impl Default for SavedSound {
    fn default() -> Self {
        Self {
            on: true,
            outputs: BTreeMap::new(),
        }
    }
}

/// What the app kept before every output had its own sound.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct OldSound {
    /// The profile each output was given on the Outputs page, by device uid.
    pub corrections: BTreeMap<String, String>,
}

/// One field of a saved sound. A field that cannot be used starts new again
/// and leaves the others alone.
fn field<T: DeserializeOwned>(saved: &Value, output: &str, name: &str) -> Option<T> {
    let value = saved.get(name).filter(|value| !value.is_null())?;
    serde_json::from_value(value.clone())
        .map_err(|error| tracing::warn!("The saved {name} of {output} is damaged: {error}"))
        .ok()
}

fn read_sound(output: &str, saved: &Value) -> OutputSound {
    let new = OutputSound::default();
    let eq: Option<GlobalEq> = field(saved, output, "eq").filter(|eq: &GlobalEq| {
        eq.validate()
            .map_err(|error| tracing::warn!("The saved EQ of {output} is not valid: {error}"))
            .is_ok()
    });
    let target: Option<TargetRef> =
        field(saved, output, "target").filter(|target: &TargetRef| target.validate().is_ok());
    OutputSound {
        name: field(saved, output, "name").unwrap_or_default(),
        correction: field(saved, output, "correction"),
        target: target.unwrap_or(new.target),
        // The entry says where the EQ came from, so it goes with it.
        eq_entry: eq.as_ref().and_then(|_| field(saved, output, "eqEntry")),
        eq: eq.unwrap_or_default(),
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

    /// The saved sound, and whether the file already holds one per output. A
    /// file that is missing or cannot be read gives nothing with the switch on,
    /// as on a fresh install.
    fn load(&self) -> (SavedSound, bool) {
        let path = self.0.path.display();
        let text = match std::fs::read_to_string(&self.0.path) {
            Ok(text) => text,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                tracing::info!("No saved sound yet, so every output starts flat.");
                return (SavedSound::default(), false);
            }
            Err(error) => {
                tracing::warn!("Could not read {path}, so every output starts flat: {error}");
                return (SavedSound::default(), false);
            }
        };
        let saved: Value = match serde_json::from_str(&text) {
            Ok(saved) => saved,
            Err(error) => {
                tracing::warn!("{path} is damaged, so every output starts flat: {error}");
                return (SavedSound::default(), false);
            }
        };
        let on = saved.get("on").and_then(Value::as_bool).unwrap_or(true);
        let Some(outputs) = saved.get("outputs").and_then(Value::as_object) else {
            // Written before every output had its own sound: one EQ for all.
            let outputs = BTreeMap::from([(String::new(), read_sound("the app", &saved))]);
            return (SavedSound { on, outputs }, false);
        };
        let outputs = outputs
            .iter()
            .map(|(output, saved)| (output.clone(), read_sound(output, saved)))
            .collect();
        (SavedSound { on, outputs }, true)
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
            tracing::warn!("Could not save the sound of the outputs: {error}");
            // The next change or the quit tries again.
            lock(&self.0.queue).unwritten.get_or_insert(sound);
        }
    }
}

impl CorrectionControl {
    /// Bring back the sound of the last run, and keep it saved from now on.
    /// `output` is the one that plays, if any does. When the file is from
    /// before every output had its own sound, the EQ and the correction in use
    /// go to that output and `old` gives the others theirs.
    pub fn restore(
        &mut self,
        store: SoundStore,
        profiles: ProfileStore,
        output: Option<&str>,
        old: impl FnOnce() -> OldSound,
    ) {
        let (saved, per_output) = store.load();
        self.settings.enabled = saved.on;
        self.others = saved.outputs;
        self.sound = self.others.remove("").unwrap_or_default();
        if !per_output {
            // Flat is a profile file without a correction.
            let corrects = |id: &String| {
                profiles
                    .get(id)
                    .is_ok_and(|profile| !matches!(profile.correction, Correction::None))
            };
            self.sound.correction = profiles.active_id().ok().flatten().filter(corrects);
            for (output, id) in old().corrections {
                if corrects(&id) {
                    self.others.entry(output).or_default().correction = Some(id);
                }
            }
            // What was heard last wins over what was only set for later.
            if let Some(output) = output {
                self.others.remove(output);
            }
        }
        self.profiles = Some(profiles);
        self.store = Some(store);
        if !output.is_some_and(|output| self.play_on(output)) {
            self.load_correction();
        }
        if !per_output {
            // At once: the old places are gone after this start.
            self.remember();
            self.flush_saved();
        }
    }

    /// Save the switch and every sound as they are now. A control without a
    /// store (the self-check's, the tests') saves nothing.
    pub(super) fn remember(&self) {
        if let Some(store) = &self.store {
            store.save(SavedSound {
                on: self.settings.enabled,
                outputs: self.sounds(),
            });
        }
    }

    /// Write a change that is still waiting. Called when the app quits.
    pub fn flush_saved(&self) {
        if let Some(store) = &self.store {
            store.flush();
        }
    }

    /// The EQ of the output that plays, as the editor shows it.
    #[cfg(test)]
    pub fn eq(&self) -> &GlobalEq {
        &self.sound.eq
    }

    /// Library entry the EQ was loaded from or last saved to.
    #[cfg(test)]
    pub fn eq_entry(&self) -> Option<&str> {
        self.sound.eq_entry.as_deref()
    }

    /// Change the EQ the app plays. The caller has validated it. Ends an
    /// audition, because an edit is always heard.
    pub fn set_eq(&mut self, eq: GlobalEq) {
        self.sound.eq = eq;
        self.audition = None;
        self.play_eq();
        self.remember();
    }

    /// Play another EQ in place of the user's, or the user's again with `None`.
    /// The editor and the saved EQ stay as they are.
    pub fn set_audition(&mut self, eq: Option<GlobalEq>) {
        self.audition = eq;
        self.play_eq();
    }

    /// Hand the target, the EQ and the headroom they need to the live chain.
    pub(super) fn play_eq(&mut self) {
        self.sync_live_rate();
        self.refresh_headroom();
    }

    /// The EQ the live chain plays.
    pub(super) fn played_eq(&self) -> &GlobalEq {
        self.audition.as_ref().unwrap_or(&self.sound.eq)
    }
}

#[cfg(test)]
mod tests;
