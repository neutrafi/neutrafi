//! The outputs a session plays on: every one that has the effect. Each gets its
//! own settings file and its own held lock, so its effect plays its own sound
//! whether or not it is the default output.

use super::platform::{self, Platform};
use super::store::{settings_bytes, OutputPaths};
use super::writer::{self, Notify, Sound, Target, WriterStatus};
use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};

/// An output whose effect plays what the app says. Dropping it gives the output
/// back its original sound.
pub struct Armed {
    output: String,
    pub paths: OutputPaths,
    pub status: Arc<Mutex<WriterStatus>>,
    /// Why the first write failed. The writer goes on trying.
    pub first_error: Option<String>,
    _lock: Box<dyn platform::HeldLock>,
}

impl Drop for Armed {
    fn drop(&mut self) {
        writer::stop(&self.output);
    }
}

pub struct Outputs {
    armed: BTreeMap<String, Armed>,
    sound: Sound,
    notify: Notify,
}

impl Outputs {
    pub fn new(sound: Sound, notify: Notify) -> Self {
        Self {
            armed: BTreeMap::new(),
            sound,
            notify,
        }
    }

    pub fn get(&self, output: &str) -> Option<&Armed> {
        self.armed.get(output)
    }

    /// Plays on `default` and on every output of `set_up`, and lets go of the
    /// others. One that fails keeps its original sound and is tried again after
    /// the next device event. The error is about `default`.
    pub fn follow(
        &mut self,
        platform: &dyn Platform,
        default: Option<&str>,
        set_up: &[String],
    ) -> Result<(), String> {
        self.armed
            .retain(|output, _| default == Some(output) || set_up.contains(output));
        // First: a lock that another Neutrafi holds is tried for a second.
        let followed = default.map_or(Ok(()), |output| self.arm(platform, output));
        for output in set_up.iter().filter(|output| default != Some(output)) {
            if let Err(error) = self.arm(platform, output) {
                tracing::warn!("{output} keeps its original sound: {error}");
            }
        }
        followed
    }

    /// Takes the lock of an output and writes its settings, unless that is done.
    fn arm(&mut self, platform: &dyn Platform, output: &str) -> Result<(), String> {
        if !self.armed.contains_key(output) {
            let armed = self.start(platform, output)?;
            self.armed.insert(output.to_string(), armed);
        }
        Ok(())
    }

    fn start(&self, platform: &dyn Platform, output: &str) -> Result<Armed, String> {
        let paths = OutputPaths::new(&platform.data_dir()?, output)?;
        // The lock comes first: another Neutrafi that holds it plays from the settings file.
        let lock = platform::acquire_lock(platform, &paths.lock)
            .map_err(|error| format!("Neutrafi could not start: {}", error.message()))?;
        let bytes = settings_bytes(&(self.sound)(output))
            .map_err(|error| format!("Could not write the Neutrafi settings: {error}."))?;
        let first_error = platform.write_file(&paths.settings, &bytes).err();
        let written = first_error.is_none().then_some(bytes);
        let status = Arc::new(Mutex::new(WriterStatus {
            error: first_error.clone(),
        }));
        writer::start(Target {
            output: output.to_string(),
            path: paths.settings.clone(),
            sound: Arc::clone(&self.sound),
            written,
            status: Arc::clone(&status),
            notify: Arc::clone(&self.notify),
        });
        Ok(Armed {
            output: output.to_string(),
            paths,
            status,
            first_error,
            _lock: lock,
        })
    }

    /// Each output with its files.
    pub fn paths(&self) -> Vec<(String, OutputPaths)> {
        self.armed
            .iter()
            .map(|(output, armed)| (output.clone(), armed.paths.clone()))
            .collect()
    }

    pub fn clear(&mut self) {
        self.armed.clear();
    }
}
