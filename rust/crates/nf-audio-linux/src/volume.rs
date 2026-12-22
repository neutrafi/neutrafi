//! The Neutrafi sink's volume: the channel volumes and mute it reports, and the
//! Props pod that carries them. The stream applies its own software volume to
//! the audio, so the engine keeps that at unity (`softVolumes`, `softMute`) and
//! the level changes only on the device. This mirrors PipeWire's filter-chain
//! `capture.volumes`.

use crate::LinuxAudioError;
use pipewire::spa::pod::deserialize::PodDeserializer;
use pipewire::spa::pod::serialize::PodSerializer;
use pipewire::spa::pod::{Object, Property, Value, ValueArray};
use pipewire::spa::sys;
use std::io::Cursor;

/// Two volumes count as the same when their device levels, the cube roots of
/// the linear volumes, differ by no more than this. Linear values cannot be
/// compared directly: 4 % on the device is only 0.000064.
const EPSILON: f32 = 1e-4;

/// Linear channel volumes and mute, as the sink reports them.
#[derive(Clone, Debug, PartialEq)]
pub struct SinkVolume {
    pub volumes: Vec<f32>,
    pub mute: bool,
}

impl SinkVolume {
    /// True when both have the same channels, mute state and levels.
    pub fn same(&self, other: &Self) -> bool {
        self.mute == other.mute
            && self.volumes.len() == other.volumes.len()
            && self
                .volumes
                .iter()
                .zip(&other.volumes)
                .all(|(a, b)| (a.cbrt() - b.cbrt()).abs() <= EPSILON)
    }
}

/// The volume keys a Props object carries. A key the object omits is `None`.
#[derive(Debug, Default, PartialEq)]
pub struct Props {
    pub volumes: Option<Vec<f32>>,
    pub mute: Option<bool>,
    pub soft_volumes: Option<Vec<f32>>,
    pub soft_mute: Option<bool>,
}

/// Parses a serialized Props object. `None` when the bytes are not one.
pub fn read_props(bytes: &[u8]) -> Option<Props> {
    let (_, value) = PodDeserializer::deserialize_any_from(bytes).ok()?;
    let Value::Object(object) = value else {
        return None;
    };
    let mut props = Props::default();
    for property in object.properties {
        match (property.key, property.value) {
            (sys::SPA_PROP_channelVolumes, Value::ValueArray(ValueArray::Float(v))) => {
                props.volumes = Some(v);
            }
            (sys::SPA_PROP_mute, Value::Bool(mute)) => props.mute = Some(mute),
            (sys::SPA_PROP_softVolumes, Value::ValueArray(ValueArray::Float(v))) => {
                props.soft_volumes = Some(v);
            }
            (sys::SPA_PROP_softMute, Value::Bool(mute)) => props.soft_mute = Some(mute),
            _ => {}
        }
    }
    Some(props)
}

/// The Props object that sets `volume` on a stream: the channel volumes and
/// mute as given, and the software volume at unity (silent when muted or when
/// a channel is at zero).
pub fn props_pod(volume: &SinkVolume) -> Result<Vec<u8>, LinuxAudioError> {
    let soft: Vec<f32> = volume
        .volumes
        .iter()
        .map(|level| {
            if volume.mute || *level <= 0.0 {
                0.0
            } else {
                1.0
            }
        })
        .collect();
    let properties = vec![
        Property::new(
            sys::SPA_PROP_channelVolumes,
            Value::ValueArray(ValueArray::Float(volume.volumes.clone())),
        ),
        Property::new(sys::SPA_PROP_mute, Value::Bool(volume.mute)),
        Property::new(
            sys::SPA_PROP_softVolumes,
            Value::ValueArray(ValueArray::Float(soft)),
        ),
        Property::new(sys::SPA_PROP_softMute, Value::Bool(volume.mute)),
    ];
    let value = Value::Object(Object {
        type_: sys::SPA_TYPE_OBJECT_Props,
        id: sys::SPA_PARAM_Props,
        properties,
    });
    let (cursor, _) = PodSerializer::serialize(Cursor::new(Vec::new()), &value)
        .map_err(|err| LinuxAudioError::PipeWire(format!("volume pod: {err:?}")))?;
    Ok(cursor.into_inner())
}

/// The volume the sink is known to hold. It stays `None` until the engine has
/// mirrored the device onto the sink, so the sink's first report is never
/// taken as a change from the user.
#[derive(Default)]
pub struct Level {
    known: Option<SinkVolume>,
}

impl Level {
    /// Records `volume` as the sink's. True when the stream must be written,
    /// that is when the value is new or the sink was never set.
    pub fn set(&mut self, volume: SinkVolume) -> bool {
        if self.known.as_ref().is_some_and(|known| known.same(&volume)) {
            return false;
        }
        self.known = Some(volume);
        true
    }

    /// The last value the sink was set to or reported, once known.
    pub fn known(&self) -> Option<&SinkVolume> {
        self.known.as_ref()
    }

    /// Merges a report from the sink. Returns the new volume when it is a
    /// change the user made, and `None` for an echo of what the engine set,
    /// for an unchanged value, or while the sink is not yet known.
    pub fn report(&mut self, props: Props) -> Option<SinkVolume> {
        let known = self.known.as_mut()?;
        let mut next = known.clone();
        if let Some(volumes) = props.volumes {
            next.volumes = volumes;
        }
        if let Some(mute) = props.mute {
            next.mute = mute;
        }
        if next.same(known) {
            return None;
        }
        *known = next.clone();
        Some(next)
    }
}

#[cfg(test)]
mod tests;
