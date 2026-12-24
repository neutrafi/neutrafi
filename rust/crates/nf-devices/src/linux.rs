//! Linux backend: PipeWire or PulseAudio outputs through `pactl`.
//!
//! `pactl` talks to PulseAudio and to PipeWire's `pipewire-pulse` server, so
//! one command covers the mainstream desktops without linking a C audio
//! library. Every call runs with `LC_ALL=C` because `pactl` localises its
//! text output and older versions format JSON numbers with the locale.
//! Parsing is pure so the host tests cover it with fixture JSON.

use crate::service::{AppMixer, DeviceBackend, DeviceMonitor};
mod format_config;
mod format_env;
mod format_write;
mod model;
mod pw_format;

use format_env::{output_within, FormatEnv, ANSWER_LIMIT};
use model::{
    parse_sink_inputs, parse_sinks, resolve_default_output, scaled_volumes, scaled_volumes_to,
    without_neutrafi, Sink, SinkInput,
};

use crate::types::{
    AudioDevice, AudioProcess, DeviceError, DeviceEvent, DeviceMute, DeviceVolume, OutputFormat,
    Platform, ProcessAudioCapability,
};
use std::fmt;
use std::io::{self, BufRead, BufReader};
use std::process::{Child, Command, Stdio};
use std::sync::{mpsc, Arc, Condvar, Mutex, OnceLock};
use std::thread;
use std::time::Duration;

/// `PA_VOLUME_NORM`: 100 % on PulseAudio's raw volume scale.
pub(super) const VOLUME_NORM: f64 = 65536.0;

const APP_MAX_PERCENT: u32 = 150;
const MIXER_DETAIL: &str = "Levels and mute use PipeWire's or PulseAudio's own volume mixer.";

/// The device events one line of `pactl subscribe` (with `LC_ALL=C`) implies,
/// for example `Event 'change' on sink #56`. A sink change may carry both the
/// list and the level; the caller sends both in order.
fn parse_events(line: &str) -> [Option<DeviceEvent>; 2] {
    let Some(rest) = line.strip_prefix("Event '") else {
        return [None, None];
    };
    let Some((kind, rest)) = rest.split_once("' on ") else {
        return [None, None];
    };
    let Some(facility) = rest.split_whitespace().next() else {
        return [None, None];
    };
    match (facility, kind) {
        ("sink", "new" | "remove") => [Some(DeviceEvent::Devices), None],
        // `change` covers volume, mute and port changes made elsewhere.
        ("sink", "change") => [Some(DeviceEvent::Devices), Some(DeviceEvent::Volume)],
        // The server object changes when the default sink or source moves.
        ("server", "change") => [Some(DeviceEvent::DefaultOutput), None],
        _ => [None, None],
    }
}

fn spawn_error(error: io::Error) -> DeviceError {
    if error.kind() == io::ErrorKind::NotFound {
        DeviceError::platform_unsupported(
            "`pactl` was not found. Install `pulseaudio-utils` (Debian, Ubuntu, Fedora) or `libpulse` (Arch) so Neutrafi can control PipeWire or PulseAudio outputs.".to_string(),
        )
    } else {
        DeviceError::Io(format!("could not run `pactl`: {error}"))
    }
}

fn command_error(stderr: &str) -> DeviceError {
    if stderr.contains("option") {
        DeviceError::platform_unsupported(format!(
            "this `pactl` cannot print JSON ({stderr}). Neutrafi needs `pactl` from PulseAudio 16 or newer."
        ))
    } else if stderr.is_empty() {
        DeviceError::Io("`pactl` failed without a message".to_string())
    } else {
        DeviceError::Io(format!("`pactl`: {stderr}"))
    }
}

fn pactl_command() -> Command {
    let mut command = Command::new("pactl");
    command.env("LC_ALL", "C").stdin(Stdio::null());
    command
}

/// Runs one `pactl` command with `LC_ALL=C`. Tests replace it.
pub(super) trait PactlRunner: fmt::Debug + Send + Sync {
    fn run(&self, args: &[&str]) -> Result<String, DeviceError>;

    /// Starts `pactl subscribe` with piped stdout. Tests replace it.
    fn subscribe(&self) -> io::Result<Child> {
        spawn_subscribe()
    }
}

#[derive(Debug)]
pub(super) struct SystemPactl;

impl PactlRunner for SystemPactl {
    fn run(&self, args: &[&str]) -> Result<String, DeviceError> {
        let output =
            output_within(pactl_command().args(args), ANSWER_LIMIT).map_err(spawn_error)?;
        if !output.status.success() {
            return Err(command_error(
                String::from_utf8_lossy(&output.stderr).trim(),
            ));
        }
        Ok(String::from_utf8_lossy(&output.stdout).into_owned())
    }
}

fn spawn_subscribe() -> io::Result<Child> {
    pactl_command()
        .arg("subscribe")
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
}

fn lock_child(slot: &Mutex<Option<Child>>) -> std::sync::MutexGuard<'_, Option<Child>> {
    slot.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

fn next_backoff(delay: Duration) -> Duration {
    (delay * 2).min(Duration::from_secs(30))
}

fn stop_requested(stop: &Arc<(Mutex<bool>, Condvar)>) -> bool {
    *stop
        .0
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

fn wait_for_stop(stop: &Arc<(Mutex<bool>, Condvar)>, delay: Duration) -> bool {
    let (flag, changed) = &**stop;
    let stopped = flag.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    if *stopped {
        return true;
    }
    let (stopped, _) = changed
        .wait_timeout(stopped, delay)
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    *stopped
}

/// The last real default output seen, while Neutrafi's stream may not be
/// linked yet. Shared across backend instances, including the measurement one.
static LAST_OUTPUT: Mutex<Option<String>> = Mutex::new(None);

#[derive(Clone, Debug)]
pub struct LinuxBackend {
    mixer_seen: OnceLock<()>,
    format: FormatEnv,
    pactl: Arc<dyn PactlRunner>,
}

impl Default for LinuxBackend {
    fn default() -> Self {
        Self {
            mixer_seen: OnceLock::new(),
            format: FormatEnv::default(),
            pactl: Arc::new(SystemPactl),
        }
    }
}

impl LinuxBackend {
    /// Every output except Neutrafi's own sink, which is never a device.
    fn sinks(&self) -> Result<Vec<Sink>, DeviceError> {
        Ok(without_neutrafi(parse_sinks(
            &self.pactl.run(&["-f", "json", "list", "sinks"])?,
        )?))
    }

    /// The sink with this uid (its base name) or its full `node.name`, as
    /// `pactl` names it now. A suffix such as `.99` can change across restarts.
    fn sink(&self, uid: &str) -> Result<Sink, DeviceError> {
        self.sinks()?
            .into_iter()
            .find(|sink| sink.name == uid || pw_format::base_name(&sink.name) == uid)
            .ok_or_else(|| DeviceError::NotFound(uid.to_string()))
    }

    fn sink_inputs(&self) -> Result<Vec<SinkInput>, DeviceError> {
        parse_sink_inputs(&self.pactl.run(&["-f", "json", "list", "sink-inputs"])?)
    }

    fn app_inputs(&self, app: &str) -> Result<Vec<SinkInput>, DeviceError> {
        let inputs: Vec<SinkInput> = self
            .sink_inputs()?
            .into_iter()
            .filter(|input| {
                !input.is_self()
                    && !input.is_engine_output()
                    && input
                        .identifier()
                        .is_some_and(|identifier| identifier.eq_ignore_ascii_case(app))
            })
            .collect();
        if inputs.is_empty() {
            return Err(DeviceError::AppNotFound(app.to_string()));
        }
        Ok(inputs)
    }
}

impl DeviceBackend for LinuxBackend {
    fn platform(&self) -> Platform {
        Platform::current()
    }

    fn list_devices(&self) -> Result<Vec<AudioDevice>, DeviceError> {
        let sinks = self.sinks()?;
        let default = self.default_output_uid()?;
        // The rates an output offers come from `pw-dump`; the list still loads without it.
        let formats = self.pw_sinks().unwrap_or_default();
        Ok(sinks
            .into_iter()
            .map(|sink| {
                let format = formats.get(pw_format::base_name(&sink.name));
                let rates = format
                    .map(|format| format.rates.clone())
                    .unwrap_or_default();
                let mut device = sink.into_device(default.as_deref());
                device.available_sample_rates = rates;
                device.sample_rate_reason = format_write::rate_reason(format);
                device
            })
            .collect())
    }

    fn default_output_uid(&self) -> Result<Option<String>, DeviceError> {
        let name = self.pactl.run(&["get-default-sink"])?;
        let name = name.trim();
        if name.is_empty() {
            return Ok(None);
        }
        // Only a Neutrafi default needs the stream lookup; a real sink is direct.
        let (sinks, inputs) = if pw_format::base_name(name) == crate::LINUX_SINK_NODE_NAME {
            (self.sinks()?, self.sink_inputs()?)
        } else {
            (Vec::new(), Vec::new())
        };
        let last = LAST_OUTPUT
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .clone();
        let resolved = resolve_default_output(name, &sinks, &inputs, last.as_deref());
        if let Some(uid) = &resolved {
            *LAST_OUTPUT
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner()) = Some(uid.clone());
        }
        Ok(resolved)
    }

    fn set_default_output(&self, uid: &str) -> Result<(), DeviceError> {
        let sink = self.sink(uid)?;
        self.pactl
            .run(&["set-default-sink", &sink.name])
            .map(|_| ())
    }

    fn get_volume(&self, uid: &str) -> Result<Option<DeviceVolume>, DeviceError> {
        Ok(self.sink(uid)?.device_volume())
    }

    fn set_volume(&self, uid: &str, level: f32) -> Result<DeviceVolume, DeviceError> {
        if !level.is_finite() {
            return Err(DeviceError::Invalid(format!(
                "volume {level} is not a number"
            )));
        }
        let sink = self.sink(uid)?;
        let values: Vec<String> = scaled_volumes(&sink.channel_volumes(), level)
            .iter()
            .map(u32::to_string)
            .collect();
        let mut args = vec!["set-sink-volume", sink.name.as_str()];
        args.extend(values.iter().map(String::as_str));
        self.pactl.run(&args)?;
        self.get_volume(uid)?
            .ok_or_else(|| DeviceError::Unsupported(format!("`{uid}` exposes no volume control")))
    }

    fn get_mute(&self, uid: &str) -> Result<Option<DeviceMute>, DeviceError> {
        Ok(Some(self.sink(uid)?.device_mute()))
    }

    fn set_mute(&self, uid: &str, muted: bool) -> Result<DeviceMute, DeviceError> {
        let sink = self.sink(uid)?;
        self.pactl
            .run(&["set-sink-mute", &sink.name, if muted { "1" } else { "0" }])?;
        Ok(self.sink(uid)?.device_mute())
    }

    fn set_sample_rate(&self, uid: &str, rate: f64) -> Result<AudioDevice, DeviceError> {
        self.set_rate(uid, rate)
    }

    fn output_format(&self, uid: &str) -> Result<OutputFormat, DeviceError> {
        self.read_format(uid)
    }

    fn set_buffer_frames(&self, uid: &str, frames: u32) -> Result<OutputFormat, DeviceError> {
        self.set_period(uid, frames)
    }

    fn set_bit_depth(&self, uid: &str, bits: u32) -> Result<OutputFormat, DeviceError> {
        self.set_depth(uid, bits)
    }

    fn list_audio_processes(&self) -> Result<Vec<AudioProcess>, DeviceError> {
        Ok(self
            .sink_inputs()?
            .into_iter()
            .filter_map(SinkInput::into_process)
            .collect())
    }

    fn process_capability(&self) -> ProcessAudioCapability {
        // Only success is remembered: at login the sound server may start later.
        if self.mixer_seen.get().is_none() {
            match self.sink_inputs() {
                Ok(_) => _ = self.mixer_seen.set(()),
                Err(DeviceError::Unsupported(detail)) => {
                    return ProcessAudioCapability::unsupported(detail)
                }
                Err(error) => {
                    return ProcessAudioCapability::unsupported(format!(
                        "Per-app levels and mute need a running PipeWire or PulseAudio server ({error})."
                    ))
                }
            }
        }
        ProcessAudioCapability::system_mixer(APP_MAX_PERCENT, MIXER_DETAIL)
    }

    fn app_mixer(&self) -> Option<&dyn AppMixer> {
        self.process_capability()
            .system_mixer
            .then_some(self as &dyn AppMixer)
    }

    fn monitor(&self) -> Result<DeviceMonitor, DeviceError> {
        let pactl = Arc::clone(&self.pactl);
        let mut first = pactl.subscribe().map_err(spawn_error)?;
        let Some(first_stdout) = first.stdout.take() else {
            let _ = first.kill();
            let _ = first.wait();
            return Err(DeviceError::Io(
                "could not start the `pactl subscribe` reader".to_string(),
            ));
        };
        let (sender, receiver) = mpsc::channel();
        let stop = Arc::new((Mutex::new(false), Condvar::new()));
        let child_slot: Arc<Mutex<Option<Child>>> = Arc::new(Mutex::new(Some(first)));
        let thread_stop = Arc::clone(&stop);
        let thread_slot = Arc::clone(&child_slot);
        let reader = thread::Builder::new()
            .name("nf-devices-pactl".to_string())
            .spawn(move || {
                let mut lines = Some(BufReader::new(first_stdout));
                let mut delay = Duration::from_secs(1);
                let mut disconnected = false;
                loop {
                    if let Some(reader) = lines.take() {
                        for line in reader.lines().map_while(Result::ok) {
                            for event in parse_events(&line).into_iter().flatten() {
                                if sender.send(event).is_err() {
                                    disconnected = true;
                                    break;
                                }
                            }
                            if disconnected {
                                break;
                            }
                        }
                    }
                    if let Some(mut child) = lock_child(&thread_slot).take() {
                        let _ = child.wait();
                    }
                    if disconnected || stop_requested(&thread_stop) {
                        break;
                    }
                    if wait_for_stop(&thread_stop, delay) {
                        break;
                    }
                    match pactl.subscribe() {
                        Ok(mut child) => {
                            let stdout = child.stdout.take();
                            let mut alive = stdout.is_some();
                            if alive {
                                // A running server keeps `pactl subscribe` alive; one that
                                // refuses the connection exits at once.
                                thread::sleep(Duration::from_millis(100));
                                alive = matches!(child.try_wait(), Ok(None));
                            }
                            // Check and store under the slot lock: a stop that lands
                            // after the check still finds this child and kills it.
                            let mut slot = lock_child(&thread_slot);
                            if alive && !stop_requested(&thread_stop) {
                                *slot = Some(child);
                                drop(slot);
                                lines = stdout.map(BufReader::new);
                                if sender.send(DeviceEvent::Devices).is_err() {
                                    break;
                                }
                                delay = Duration::from_secs(1);
                            } else {
                                drop(slot);
                                let _ = child.kill();
                                let _ = child.wait();
                                delay = next_backoff(delay);
                                // Check the stop flag before waiting again.
                                if stop_requested(&thread_stop) {
                                    break;
                                }
                            }
                        }
                        Err(_) => {
                            delay = next_backoff(delay);
                        }
                    }
                }
            })
            .map_err(|error| {
                DeviceError::Io(format!(
                    "could not start the `pactl subscribe` reader: {error}"
                ))
            })?;
        Ok(DeviceMonitor::new(receiver, move || {
            {
                let (flag, changed) = &*stop;
                *flag.lock().unwrap_or_else(|poisoned| poisoned.into_inner()) = true;
                changed.notify_all();
            }
            if let Some(mut child) = lock_child(&child_slot).take() {
                let _ = child.kill();
                let _ = child.wait();
            }
            let _ = reader.join();
        }))
    }
}

impl AppMixer for LinuxBackend {
    fn set_app_level(&self, app: &str, percent: u32) -> Result<(), DeviceError> {
        let inputs = self.app_inputs(app)?;
        let target = f64::from(percent.min(APP_MAX_PERCENT)) * VOLUME_NORM / 100.0;
        let mut succeeded = 0usize;
        let mut last_error = None;
        for input in inputs {
            let values: Vec<String> = scaled_volumes_to(&input.channel_volumes(), target)
                .iter()
                .map(u32::to_string)
                .collect();
            let mut args = vec!["set-sink-input-volume".to_string(), input.index.to_string()];
            args.extend(values);
            let args: Vec<&str> = args.iter().map(String::as_str).collect();
            match self.pactl.run(&args) {
                Ok(_) => succeeded += 1,
                Err(error) => last_error = Some(error),
            }
        }
        if succeeded > 0 {
            Ok(())
        } else {
            Err(last_error.unwrap_or_else(|| DeviceError::AppNotFound(app.to_string())))
        }
    }

    fn set_app_mute(&self, app: &str, muted: bool) -> Result<(), DeviceError> {
        let inputs = self.app_inputs(app)?;
        let value = if muted { "1" } else { "0" };
        let mut succeeded = 0usize;
        let mut last_error = None;
        for input in inputs {
            let index = input.index.to_string();
            match self.pactl.run(&["set-sink-input-mute", &index, value]) {
                Ok(_) => succeeded += 1,
                Err(error) => last_error = Some(error),
            }
        }
        if succeeded > 0 {
            Ok(())
        } else {
            Err(last_error.unwrap_or_else(|| DeviceError::AppNotFound(app.to_string())))
        }
    }
}

#[cfg(test)]
#[path = "linux/tests/fake_pactl.rs"]
mod fake_pactl;

#[cfg(test)]
#[path = "linux/tests/fake_pactl_calls.rs"]
mod fake_pactl_calls;

// These tests start `sh` and `sleep`, which a Windows PC does not have.
#[cfg(test)]
#[cfg(unix)]
#[path = "linux/tests/fake_pactl_monitor.rs"]
mod fake_pactl_monitor;

#[cfg(test)]
mod tests;

#[cfg(test)]
#[path = "linux/tests/neutrafi.rs"]
mod neutrafi;

#[cfg(test)]
#[path = "linux/tests/process.rs"]
mod process;
