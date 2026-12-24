//! Linux output format: read from `pw-dump`, written as Neutrafi's rule for an
//! ALSA output. A write restarts WirePlumber, so the device keeps the format
//! after Neutrafi quits. A value of zero means "the system's choice" and
//! removes Neutrafi's setting for that value.

use super::format_config::{self, Layout, Rule};
use super::format_env::{ensure_restartable, layout, restart};
use super::pw_format::{base_name, format_for_bits, parse_sinks, SinkFormat};
use super::LinuxBackend;
use crate::service::DeviceBackend;
use crate::types::{AudioDevice, DeviceError, OutputFormat};
use std::collections::BTreeMap;
use std::fs;
use std::io;
use std::path::Path;
use std::thread;

/// Why an output that is not ALSA cannot be written.
const NOT_ALSA: &str = "This output is not an ALSA device. PipeWire chooses its rate and format, so Neutrafi cannot write them.";
const SHARED: &str =
    "This output shares its device with others, so Neutrafi cannot change its format.";

/// Why Neutrafi cannot write the format of this output, if so.
fn fixed_reason(sink: &SinkFormat) -> Option<String> {
    let reason = if sink.shared { SHARED } else { NOT_ALSA };
    (!sink.alsa).then(|| reason.to_string())
}

impl LinuxBackend {
    /// Every sink in `pw-dump`, keyed by its base name, which is the uid. An
    /// output with Neutrafi's rule reports the lists stored when that rule was
    /// first written, since the rule itself narrows what the node offers. A
    /// hand-edited file is refused on write; reads keep the node's own lists.
    pub(super) fn pw_sinks(&self) -> Result<BTreeMap<String, SinkFormat>, DeviceError> {
        let mut sinks = parse_sinks(&self.format.runner.run("pw-dump", &[])?)?;
        for rule in self.stored_rules().unwrap_or_default() {
            if let (Some(rates), Some(formats), Some(sink)) = (
                rule.offered_rates,
                rule.offered_formats,
                sinks.get_mut(&rule.node),
            ) {
                sink.offer(rates.into_iter().map(f64::from).collect(), formats);
            }
        }
        Ok(sinks)
    }

    /// The rules in Neutrafi's file, whichever WirePlumber layout holds it.
    fn stored_rules(&self) -> Result<Vec<Rule>, DeviceError> {
        let Some(home) = &self.format.config_home else {
            return Ok(Vec::new());
        };
        for layout in [Layout::Conf05, Layout::Lua04] {
            let path = home
                .join("wireplumber")
                .join(layout.dir())
                .join(layout.file_name());
            let text = read_or_empty(&path)?;
            if !text.is_empty() {
                return format_config::parse(layout, &text).map_err(|reason| {
                    DeviceError::Unsupported(format!("{}: {reason}", path.display()))
                });
            }
        }
        Ok(Vec::new())
    }

    fn sink_format(&self, uid: &str) -> Result<SinkFormat, DeviceError> {
        self.pw_sinks()?
            .remove(base_name(uid))
            .ok_or_else(|| DeviceError::NotFound(uid.to_string()))
    }

    /// The sink, when Neutrafi can write its format.
    fn writable_sink(&self, uid: &str) -> Result<SinkFormat, DeviceError> {
        let sink = self.sink_format(uid)?;
        match fixed_reason(&sink) {
            None => Ok(sink),
            Some(reason) => Err(DeviceError::Unsupported(reason)),
        }
    }

    /// The format one output runs in, as `pw-dump` reports it.
    pub(super) fn read_format(&self, uid: &str) -> Result<OutputFormat, DeviceError> {
        let sink = self.sink_format(uid)?;
        let channels = match sink.channels {
            Some(channels) => channels,
            None => super::model::parse_sample_spec(&self.sink(uid)?.sample_specification).0,
        };
        Ok(output_format(&sink, channels))
    }

    /// Sets the sample rate of an ALSA output. Zero removes Neutrafi's rate.
    pub(super) fn set_rate(&self, uid: &str, rate: f64) -> Result<AudioDevice, DeviceError> {
        let sink = self.writable_sink(uid)?;
        let value = if rate == 0.0 {
            None
        } else {
            if !rate.is_finite() || rate < 1.0 {
                return Err(DeviceError::Invalid(format!("{rate} is not a sample rate")));
            }
            let rate = rate.round() as u32;
            if !sink.rates.is_empty() && !offered(&sink.rates, f64::from(rate)) {
                return Err(DeviceError::Invalid(format!(
                    "{rate} Hz is not offered by this output"
                )));
            }
            Some(rate)
        };
        self.write_rule(uid, &sink, |rule| rule.rate = value)?;
        self.settled(|| {
            self.list_devices()?
                .into_iter()
                .find(|device| device.uid == base_name(uid))
                .ok_or_else(|| DeviceError::NotFound(uid.to_string()))
        })
    }

    /// Sets the bit depth of an ALSA output by writing the format name it
    /// offers for that depth. Zero removes Neutrafi's setting.
    pub(super) fn set_depth(&self, uid: &str, bits: u32) -> Result<OutputFormat, DeviceError> {
        let sink = self.writable_sink(uid)?;
        let value = match bits {
            0 => None,
            16 | 24 | 32 => {
                if sink.formats.is_empty() {
                    return Err(DeviceError::Unsupported(
                        "PipeWire did not report the sample formats this output offers."
                            .to_string(),
                    ));
                }
                let name = format_for_bits(&sink.formats, bits).ok_or_else(|| {
                    DeviceError::Invalid(format!("this output does not offer {bits}-bit"))
                })?;
                Some(name.to_string())
            }
            _ => {
                return Err(DeviceError::Invalid(format!(
                    "{bits}-bit is not a format Neutrafi writes"
                )))
            }
        };
        self.write_rule(uid, &sink, |rule| rule.format = value)?;
        self.settled(|| self.read_format(uid))
    }

    /// Sets the buffer (ALSA period) of an ALSA output in frames. Zero removes
    /// Neutrafi's setting.
    pub(super) fn set_period(&self, uid: &str, frames: u32) -> Result<OutputFormat, DeviceError> {
        let sink = self.writable_sink(uid)?;
        let value = (frames > 0).then_some(frames);
        self.write_rule(uid, &sink, |rule| rule.period = value)?;
        self.settled(|| self.read_format(uid))
    }

    /// Writes one value of one output into Neutrafi's file, then restarts
    /// WirePlumber. Every check that can refuse runs before the file changes. When
    /// the restart fails the old file comes back, so that the change does not take
    /// effect by surprise at the next login.
    fn write_rule(
        &self,
        uid: &str,
        sink: &SinkFormat,
        edit: impl FnOnce(&mut Rule),
    ) -> Result<(), DeviceError> {
        let runner = self.format.runner.as_ref();
        let layout = layout(runner)?;
        let dir = self
            .format
            .config_home
            .as_ref()
            .map(|home| home.join("wireplumber").join(layout.dir()))
            .ok_or_else(|| {
                DeviceError::Unsupported(
                    "Neutrafi cannot find your config folder ($XDG_CONFIG_HOME or $HOME). Nothing was changed.".to_string(),
                )
            })?;
        ensure_restartable(runner)?;
        let path = dir.join(layout.file_name());
        let text = read_or_empty(&path)?;
        let rules = format_config::parse(layout, &text).map_err(|reason| {
            DeviceError::Unsupported(format!(
                "Neutrafi will not change {}, because {reason}. Nothing was changed.",
                path.display()
            ))
        })?;
        // The first rule for an output stores what the node offered before it.
        let node = base_name(uid);
        let first = !rules.iter().any(|rule| rule.node == node);
        let rules = format_config::update(rules, node, move |rule| {
            if first {
                rule.offered_rates = Some(sink.rates.iter().map(|rate| *rate as u32).collect());
                rule.offered_formats = Some(sink.formats.clone());
            }
            edit(rule);
        })
        .map_err(DeviceError::Invalid)?;
        write_or_remove(&path, &format_config::render(layout, &rules))?;
        if let Err(error) = restart(runner) {
            write_or_remove(&path, &text)?;
            return Err(error);
        }
        Ok(())
    }

    /// Reads again while the restarted sound server brings its outputs back.
    fn settled<T>(
        &self,
        mut read: impl FnMut() -> Result<T, DeviceError>,
    ) -> Result<T, DeviceError> {
        let mut attempt = 1;
        loop {
            match read() {
                Err(DeviceError::NotFound(_)) if attempt < self.format.attempts => {
                    attempt += 1;
                    thread::sleep(self.format.settle);
                }
                other => return other,
            }
        }
    }
}

/// The format report for one sink, with the reason it cannot be written.
pub(super) fn output_format(sink: &SinkFormat, channels: u32) -> OutputFormat {
    OutputFormat {
        channels,
        buffer_frames: sink.period_frames,
        buffer_frames_range: None,
        buffer_writable: sink.alsa,
        bit_depth: sink.bit_depth,
        available_bit_depths: sink.bit_depths.clone(),
        bit_depth_writable: sink.alsa,
        read_only_reason: fixed_reason(sink),
    }
}

/// Why a device's sample rate cannot be changed here. Only ALSA sinks are written.
pub(super) fn rate_reason(format: Option<&SinkFormat>) -> Option<String> {
    format.and_then(fixed_reason)
}

fn offered(rates: &[f64], rate: f64) -> bool {
    rates.iter().any(|offered| (offered - rate).abs() < 0.5)
}

fn read_or_empty(path: &Path) -> Result<String, DeviceError> {
    match fs::read_to_string(path) {
        Ok(text) => Ok(text),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(String::new()),
        Err(error) => Err(io_error(path, &error)),
    }
}

/// Writes through a temp file in the same folder, then renames it into place.
/// An empty text removes the file. The temp name ends in `.tmp`, which
/// WirePlumber does not read.
fn write_or_remove(path: &Path, text: &str) -> Result<(), DeviceError> {
    if text.is_empty() {
        return match fs::remove_file(path) {
            Ok(()) => Ok(()),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
            Err(error) => Err(io_error(path, &error)),
        };
    }
    let (Some(dir), Some(name)) = (path.parent(), path.file_name()) else {
        return Err(DeviceError::Io(format!(
            "`{}` has no folder",
            path.display()
        )));
    };
    fs::create_dir_all(dir).map_err(|error| io_error(dir, &error))?;
    let temp = dir.join(format!("{}.tmp", name.to_string_lossy()));
    let written = fs::write(&temp, text).and_then(|()| fs::rename(&temp, path));
    if let Err(error) = written {
        let _ = fs::remove_file(&temp);
        return Err(io_error(path, &error));
    }
    Ok(())
}

fn io_error(path: &Path, error: &io::Error) -> DeviceError {
    DeviceError::Io(format!("{}: {error}", path.display()))
}

#[cfg(test)]
#[path = "tests/format_write.rs"]
mod tests;
