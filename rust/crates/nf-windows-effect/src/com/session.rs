//! What LockForProcess builds for the endpoint effect: the settings reader, the
//! chain at the stream's rate, and the worker that keeps them in step with the app.
//! Not real-time: files are read here and the chain is allocated.

use crate::liveness::FileLock;
use crate::log::{EffectLog, EventLog};
use crate::paths::data_dir;
use crate::render::Render;
use crate::settings::{idle_params, validate_for_rate, FileSettings, SettingsError};
use crate::supervisor::Supervisor;
use crate::worker::Worker;
use nf_audio_windows::ids::{effect_log_path, live_lock_path, live_settings_path};
use nf_live::build_live_chain;

/// Builds the chain for one output and starts its worker. `key` is the endpoint key.
pub(super) fn start(
    key: &str,
    rate: u32,
    channels: usize,
    max_frames: usize,
) -> Result<(Render, Worker), String> {
    let data = data_dir();
    let settings = FileSettings::new(live_settings_path(&data, key));
    let stamp = settings.stamp();
    let log = EffectLog::new(effect_log_path(&data));
    // The settings read now decide what the chain is built with; the worker takes over from here.
    let accepted = match settings
        .read()
        .and_then(|params| validate_for_rate(&params, rate).map(|()| params))
    {
        Ok(params) => Some(params),
        Err(SettingsError::Missing) => None,
        Err(error) => {
            log.event(&format!("{}: {}", settings.name(), error.describe()));
            None
        }
    };
    // The chain starts dry; the worker publishes the playing state once the app is seen.
    let mut built = accepted.clone().unwrap_or_else(idle_params);
    built.process = false;
    let (chain, publisher) = build_live_chain(&built, rate)?;
    let render = Render::new(chain, f64::from(rate), channels, max_frames);
    let lock = FileLock::new(live_lock_path(&data, key));
    let supervisor = Supervisor::new(settings, lock, publisher, log, rate, accepted, stamp);
    let worker = Worker::start(supervisor).map_err(|error| error.to_string())?;
    Ok((render, worker))
}
