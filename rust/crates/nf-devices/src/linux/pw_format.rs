//! The real format of each PipeWire sink, from `pw-dump` JSON: the rate and
//! sample format the node runs in, the ALSA period it asked for, and the
//! formats the device offers in its `EnumFormat` param.

use crate::types::DeviceError;
use serde_json::Value;
use std::collections::BTreeMap;

/// The standard rates Neutrafi offers. A device that reports a range gets the
/// standard rates inside it.
pub(super) const STANDARD_RATES: [f64; 6] =
    [44_100.0, 48_000.0, 88_200.0, 96_000.0, 176_400.0, 192_000.0];

/// The sample formats Neutrafi writes. `S24LE` is packed 3-byte samples and
/// `S24_32LE` is 24 bits in a 32-bit container: an output offers one or the
/// other, so Neutrafi writes the name the output offers.
pub(super) const WRITABLE_FORMATS: [&str; 4] = ["S16LE", "S24LE", "S24_32LE", "S32LE"];

/// One `Audio/Sink` node as `pw-dump` shows it.
#[derive(Clone, Debug, Default, PartialEq)]
pub(super) struct SinkFormat {
    /// Created by the ALSA monitor. Only these are written to.
    pub(super) alsa: bool,
    /// One of several outputs that PipeWire makes from one ALSA device. It has no
    /// ALSA sink of its own, so a rule for it would do nothing.
    pub(super) shared: bool,
    pub(super) channels: Option<u32>,
    /// The rate the node currently runs at.
    pub(super) rate: Option<f64>,
    /// Bits per sample of the current format.
    pub(super) bit_depth: Option<u32>,
    /// `api.alsa.period-size` as configured. `None` means PipeWire's default.
    pub(super) period_frames: Option<u32>,
    pub(super) rates: Vec<f64>,
    /// The bits per sample of each offered format.
    pub(super) bit_depths: Vec<u32>,
    /// The offered sample formats Neutrafi writes, from [`WRITABLE_FORMATS`].
    pub(super) formats: Vec<String>,
}

impl SinkFormat {
    /// Replaces what the sink offers with a list stored before Neutrafi's rule
    /// forced the node's own values.
    pub(super) fn offer(&mut self, rates: Vec<f64>, formats: Vec<String>) {
        self.bit_depths = bit_depths_of(&formats);
        self.rates = rates;
        self.formats = formats;
    }
}

/// The name without WirePlumber's duplicate suffix: `.N` at the end, as in
/// `alsa_output.x.iec958-stereo.99` (base `alsa_output.x.iec958-stereo`).
pub(super) fn base_name(name: &str) -> &str {
    match name.rsplit_once('.') {
        Some((base, digits))
            if !base.is_empty()
                && !digits.is_empty()
                && digits.bytes().all(|b| b.is_ascii_digit()) =>
        {
            base
        }
        _ => name,
    }
}

/// Every `Audio/Sink` node in a `pw-dump` listing, keyed by its [`base_name`].
pub(super) fn parse_sinks(json: &str) -> Result<BTreeMap<String, SinkFormat>, DeviceError> {
    let value: Value = serde_json::from_str(json)
        .map_err(|error| DeviceError::Io(format!("could not read `pw-dump` output: {error}")))?;
    let objects = value
        .as_array()
        .ok_or_else(|| DeviceError::Io("`pw-dump` output is not a list of objects".to_string()))?;
    Ok(objects
        .iter()
        .filter(|object| {
            object["type"]
                .as_str()
                .is_some_and(|kind| kind.ends_with("Interface:Node"))
        })
        .filter_map(|object| {
            let info = &object["info"];
            let props = &info["props"];
            if props["media.class"].as_str() != Some("Audio/Sink") {
                return None;
            }
            let name = base_name(props["node.name"].as_str()?).to_string();
            Some((name, sink_format(props, &info["params"])))
        })
        .collect())
}

fn sink_format(props: &Value, params: &Value) -> SinkFormat {
    let format = first(&params["Format"]);
    let alsa = props["factory.name"].as_str() == Some("api.alsa.pcm.sink");
    let mut sink = SinkFormat {
        alsa,
        shared: !alsa && props["device.api"].as_str() == Some("alsa"),
        channels: format["channels"].as_u64().map(|value| value as u32),
        rate: format["rate"].as_f64(),
        bit_depth: format["format"].as_str().and_then(bits_of),
        period_frames: period_frames(&first(&params["Props"])["params"]),
        ..SinkFormat::default()
    };
    for entry in params["EnumFormat"].as_array().into_iter().flatten() {
        if entry["mediaSubtype"].as_str() != Some("raw") {
            continue;
        }
        if sink.channels.is_none() {
            sink.channels = entry["channels"].as_u64().map(|value| value as u32);
        }
        for name in choices(&entry["format"])
            .iter()
            .filter_map(|value| value.as_str())
        {
            if WRITABLE_FORMATS.contains(&name) {
                sink.formats.push(name.to_string());
            }
        }
        sink.rates.extend(offered_rates(&entry["rate"]));
    }
    sink.rates.sort_by(f64::total_cmp);
    sink.rates.dedup();
    sink.formats.sort();
    sink.formats.dedup();
    sink.bit_depths = bit_depths_of(&sink.formats);
    sink
}

/// The first element of a list, or the value itself when `pw-dump` wrote an
/// object. Missing values read as `null`.
fn first(value: &Value) -> Value {
    match value {
        Value::Array(items) => items.first().cloned().unwrap_or(Value::Null),
        other => other.clone(),
    }
}

/// `api.alsa.period-size` from the flat `[key, value, key, value]` list of the
/// `Props` param. Zero, or no entry, is PipeWire's default.
fn period_frames(pairs: &Value) -> Option<u32> {
    let items = pairs.as_array()?;
    let index = items
        .iter()
        .position(|item| item.as_str() == Some("api.alsa.period-size"))?;
    let frames = items.get(index + 1)?.as_u64()?;
    (frames > 0).then_some(frames as u32)
}

/// The values a `pw-dump` choice offers: a plain value, or the `default` and
/// `altN` entries of a choice object.
fn choices(value: &Value) -> Vec<Value> {
    match value {
        Value::Object(map) => map
            .iter()
            .filter(|(key, _)| key.as_str() == "default" || key.starts_with("alt"))
            .map(|(_, value)| value.clone())
            .collect(),
        Value::Null => Vec::new(),
        plain => vec![plain.clone()],
    }
}

/// Discrete rates, or the standard rates inside a `{min, max}` range.
fn offered_rates(value: &Value) -> Vec<f64> {
    if let (Some(min), Some(max)) = (value["min"].as_f64(), value["max"].as_f64()) {
        let mut rates: Vec<f64> = STANDARD_RATES
            .iter()
            .copied()
            .filter(|rate| *rate >= min && *rate <= max)
            .collect();
        rates.extend(
            value["default"]
                .as_f64()
                .filter(|rate| *rate >= min && *rate <= max),
        );
        return rates;
    }
    choices(value).iter().filter_map(Value::as_f64).collect()
}

/// The bit depths of a list of format names, sorted and without repeats.
pub(super) fn bit_depths_of(formats: &[String]) -> Vec<u32> {
    let mut depths: Vec<u32> = formats.iter().filter_map(|name| bits_of(name)).collect();
    depths.sort_unstable();
    depths.dedup();
    depths
}

/// The format name an output offers for `bits`: `S24_32LE` before `S24LE` for
/// 24 bits, because onboard cards often offer only the 32-bit container.
pub(super) fn format_for_bits(formats: &[String], bits: u32) -> Option<&str> {
    let preferred: &[&str] = match bits {
        16 => &["S16LE"],
        24 => &["S24_32LE", "S24LE"],
        32 => &["S32LE"],
        _ => return None,
    };
    preferred
        .iter()
        .find(|name| formats.iter().any(|offered| offered == *name))
        .copied()
}

/// Bits per sample of a PipeWire sample format name, such as `S24LE` (24),
/// `S24_32LE` (24 in a 32-bit container) or `S32LE` (32).
pub(super) fn bits_of(format: &str) -> Option<u32> {
    let base = format.trim_end_matches("LE").trim_end_matches("BE");
    match base {
        "U8" => Some(8),
        "S16" => Some(16),
        "S24" | "S24_32" => Some(24),
        "S32" => Some(32),
        _ => None,
    }
}

#[cfg(test)]
#[path = "tests/pw_format.rs"]
mod tests;
