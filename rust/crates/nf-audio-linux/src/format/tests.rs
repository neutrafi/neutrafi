use super::*;
use pipewire::spa::pod::serialize::PodSerializer;
use pipewire::spa::pod::{Object, Property};
use pipewire::spa::utils::Id;
use std::io::Cursor;

/// A serialized Format object with the given media subtype.
fn format_with_subtype(subtype: u32) -> Vec<u8> {
    let value = Value::Object(Object {
        type_: sys::SPA_TYPE_OBJECT_Format,
        id: sys::SPA_PARAM_Format,
        properties: vec![
            Property::new(
                sys::SPA_FORMAT_mediaType,
                Value::Id(Id(sys::SPA_MEDIA_TYPE_audio)),
            ),
            Property::new(sys::SPA_FORMAT_mediaSubtype, Value::Id(Id(subtype))),
        ],
    });
    PodSerializer::serialize(Cursor::new(Vec::new()), &value)
        .expect("format pod")
        .0
        .into_inner()
}

#[test]
fn raw_audio_is_pcm_and_iec958_is_encoded() {
    assert_eq!(
        kind_of(&format_with_subtype(sys::SPA_MEDIA_SUBTYPE_raw)),
        Some(Kind::Pcm)
    );
    assert_eq!(
        kind_of(&format_with_subtype(sys::SPA_MEDIA_SUBTYPE_iec958)),
        Some(Kind::Encoded)
    );
}

#[test]
fn pipewire_float_ports_are_pcm_too() {
    assert_eq!(
        kind_of(&format_with_subtype(sys::SPA_MEDIA_SUBTYPE_dsp)),
        Some(Kind::Pcm)
    );
    assert_eq!(
        kind_of(&format_with_subtype(sys::SPA_MEDIA_SUBTYPE_dsd)),
        Some(Kind::Encoded)
    );
}

#[test]
fn bytes_without_a_subtype_are_unknown() {
    assert_eq!(kind_of(&[0, 0, 0, 0]), None);
}
