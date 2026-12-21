//! Reads a stream format from an `IAudioMediaType`, without releasing it.

use crate::format::Format;
use std::ffi::c_void;
use std::ptr;
use windows::core::{Interface, GUID};
use windows::Win32::Media::Audio::Apo::IAudioMediaType;
use windows::Win32::Media::Audio::{WAVEFORMATEX, WAVEFORMATEXTENSIBLE};

/// `WAVE_FORMAT_EXTENSIBLE`.
const FORMAT_EXTENSIBLE: u16 = 0xFFFE;
/// `WAVE_FORMAT_IEEE_FLOAT`.
const FORMAT_IEEE_FLOAT: u16 = 0x0003;
/// `KSDATAFORMAT_SUBTYPE_IEEE_FLOAT`.
const SUBTYPE_IEEE_FLOAT: GUID = GUID::from_u128(0x00000003_0000_0010_8000_00aa00389b71);

/// The format of a media type, or `None` when it is compressed or unreadable.
pub(super) fn read(media: &IAudioMediaType) -> Option<Format> {
    // SAFETY: `media` is a live interface; the call only reads its state.
    let compressed = unsafe { media.IsCompressedFormat() }.ok()?;
    if compressed.as_bool() {
        return None;
    }
    // SAFETY: the format belongs to `media` and stays valid while it lives; it is read as a copy.
    let base_ptr = unsafe { media.GetAudioFormat() };
    if base_ptr.is_null() {
        return None;
    }
    // SAFETY: `base_ptr` points at a WAVEFORMATEX; the packed structure is read unaligned.
    let base: WAVEFORMATEX = unsafe { ptr::read_unaligned(base_ptr) };
    let tag = base.wFormatTag;
    let bits = base.wBitsPerSample;
    let float32 = if tag == FORMAT_EXTENSIBLE {
        if base.cbSize < 22 {
            return None;
        }
        // SAFETY: an extensible format has the extension after the base structure, as `cbSize` says.
        let extended: WAVEFORMATEXTENSIBLE =
            unsafe { ptr::read_unaligned(base_ptr.cast::<WAVEFORMATEXTENSIBLE>()) };
        let subformat = extended.SubFormat;
        subformat == SUBTYPE_IEEE_FLOAT && bits == 32
    } else {
        tag == FORMAT_IEEE_FLOAT && bits == 32
    };
    Some(Format {
        float32,
        channels: base.nChannels,
        rate: base.nSamplesPerSec,
        bits,
        block_align: base.nBlockAlign,
    })
}

/// A new reference to `media`, as a raw interface pointer for the engine to own.
pub(super) fn share(media: &IAudioMediaType) -> *mut c_void {
    media.clone().into_raw()
}
