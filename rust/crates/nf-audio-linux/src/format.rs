//! Whether a stream plays PCM or an encoded bitstream (IEC958, Dolby, DTS and
//! the rest). The engine reads the negotiated `Format` param of the stream's
//! output ports: an IEC958 output negotiates `iec958`. The `EnumFormat` list is
//! no guide, because an unlinked stream offers the adapter's PCM list. Encoded
//! streams stay on their device, uncorrected.

use pipewire::spa::pod::deserialize::PodDeserializer;
use pipewire::spa::pod::Value;
use pipewire::spa::sys;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Pcm,
    Encoded,
}

/// The kind a format pod names. Raw and `dsp` (PipeWire's float PCM ports) are
/// PCM; any other media subtype (IEC958, DSD, ...) is an encoded bitstream.
/// `None` when the pod names no subtype.
pub fn kind_of(bytes: &[u8]) -> Option<Kind> {
    let (_, value) = PodDeserializer::deserialize_any_from(bytes).ok()?;
    let Value::Object(object) = value else {
        return None;
    };
    let subtype = object
        .properties
        .iter()
        .find(|property| property.key == sys::SPA_FORMAT_mediaSubtype)?;
    match subtype.value {
        Value::Id(pipewire::spa::utils::Id(id))
            if id == sys::SPA_MEDIA_SUBTYPE_raw || id == sys::SPA_MEDIA_SUBTYPE_dsp =>
        {
            Some(Kind::Pcm)
        }
        Value::Id(_) => Some(Kind::Encoded),
        _ => None,
    }
}

#[cfg(test)]
mod tests;
