//! Shared-mode, event-driven WASAPI streams in 32-bit float at the plan's rate,
//! and the MMCSS registration the audio threads hold. Streams are raw where the
//! device offers it, so its noise suppression, gain control or loudness effects
//! do not change a sweep. An endpoint effect, such as Neutrafi's own, still runs.

use super::com::com_error;
use super::endpoints::{enhancements_off, offers_raw};
use super::errors::stream_error;
use super::route::default_channel_mask;
use nf_measure::MeasureError;
use windows::core::w;
use windows::core::{Interface, GUID, PCWSTR};
use windows::Win32::Foundation::{CloseHandle, HANDLE};
use windows::Win32::Media::Audio::{
    AudioCategory_Other, AudioClientProperties, IAudioClient, IAudioClient2, IMMDevice,
    AUDCLNT_SHAREMODE_SHARED, AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM,
    AUDCLNT_STREAMFLAGS_EVENTCALLBACK, AUDCLNT_STREAMFLAGS_SRC_DEFAULT_QUALITY,
    AUDCLNT_STREAMOPTIONS_RAW, WAVEFORMATEX, WAVEFORMATEXTENSIBLE, WAVEFORMATEXTENSIBLE_0,
};
use windows::Win32::System::Com::{CoTaskMemFree, CLSCTX_ALL};
use windows::Win32::System::Threading::{
    AvRevertMmThreadCharacteristics, AvSetMmThreadCharacteristicsW, CreateEventW,
};

const WAVE_FORMAT_EXTENSIBLE: u16 = 0xFFFE;
/// `KSDATAFORMAT_SUBTYPE_IEEE_FLOAT`.
const FLOAT_SUBTYPE: GUID = GUID::from_u128(0x0000_0003_0000_0010_8000_00aa_0038_9b71);
const FLOAT_BITS: u16 = 32;
const FLOAT_BYTES: u32 = 4;
/// Size of the extensible tail of a WAVEFORMATEX, after `cbSize`.
const EXTENSIBLE_TAIL: u16 = 22;
/// Engine buffer for the shared stream, in 100 ns units (100 ms).
const BUFFER_DURATION: i64 = 1_000_000;

/// Channels, rate and channel mask of a device's shared-mode mix format.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct MixFormat {
    pub(super) channels: u32,
    pub(super) sample_rate: u32,
    /// Speaker mask of an extensible format; 0 when the format has none.
    pub(super) mask: u32,
}

/// The mix format of an activated client. Read-only: the buffer is freed here.
pub(super) fn mix_format(client: &IAudioClient) -> Result<MixFormat, MeasureError> {
    // SAFETY: GetMixFormat returns a CoTaskMemAlloc'd WAVEFORMATEX that this call owns. It is
    // read unaligned, the mask only when the extensible form says it exists, and then freed once.
    let format = unsafe {
        let raw = client
            .GetMixFormat()
            .map_err(|error| com_error("mix format", &error))?;
        let base = raw.read_unaligned();
        let mask = if base.wFormatTag == WAVE_FORMAT_EXTENSIBLE && base.cbSize >= EXTENSIBLE_TAIL {
            raw.cast::<WAVEFORMATEXTENSIBLE>()
                .read_unaligned()
                .dwChannelMask
        } else {
            0
        };
        CoTaskMemFree(Some(raw.cast_const().cast()));
        MixFormat {
            channels: u32::from(base.nChannels),
            sample_rate: base.nSamplesPerSec,
            mask,
        }
    };
    if format.channels == 0 {
        return Err(MeasureError::Backend(
            "the audio device reports no channels".to_string(),
        ));
    }
    Ok(format)
}

/// An activated audio client.
pub(super) struct Activated {
    pub(super) client: IAudioClient,
    /// Whether its stream skips the maker's and Windows' stream and mode effects.
    pub(super) raw: bool,
}

/// Activates the audio client of `device`, raw when the device offers that. Every caller goes
/// through here because the raw mix format can differ from the processed one.
pub(super) fn activate(device: &IMMDevice, capture: bool) -> Result<Activated, MeasureError> {
    // SAFETY: Activate writes one owned IAudioClient through its return value. `device` is live
    // for the call, and CLSCTX_ALL with no activation parameters is the documented form.
    let client: IAudioClient = unsafe { device.Activate(CLSCTX_ALL, None) }
        .map_err(|error| stream_error(error.code().0 as u32, capture))?;
    let raw = offers_raw(device) && request_raw(&client).is_ok();
    Ok(Activated { client, raw })
}

/// Asks for a raw stream. Must come before the client is initialised.
fn request_raw(client: &IAudioClient) -> windows::core::Result<()> {
    let properties = AudioClientProperties {
        cbSize: size_of::<AudioClientProperties>() as u32,
        bIsOffload: false.into(),
        eCategory: AudioCategory_Other,
        Options: AUDCLNT_STREAMOPTIONS_RAW,
    };
    // SAFETY: `properties` lives on this stack frame with its own size in `cbSize`;
    // SetClientProperties copies it before returning.
    unsafe {
        client
            .cast::<IAudioClient2>()?
            .SetClientProperties(&raw const properties)
    }
}

/// Auto-reset event handle, closed when dropped.
pub(super) struct Event(HANDLE);

impl Event {
    fn create() -> Result<Self, MeasureError> {
        // SAFETY: no security attributes, no name, auto-reset and unsignalled: the call takes no
        // pointers it keeps.
        let handle = unsafe { CreateEventW(None, false, false, PCWSTR::null()) }
            .map_err(|error| com_error("event", &error))?;
        Ok(Self(handle))
    }

    pub(super) fn raw(&self) -> HANDLE {
        self.0
    }
}

impl Drop for Event {
    fn drop(&mut self) {
        // SAFETY: the handle came from CreateEventW and is closed only here, once.
        unsafe {
            let _ = CloseHandle(self.0);
        }
    }
}

/// An initialised shared stream. The client is dropped before COM is released.
pub(super) struct Stream {
    pub(super) client: IAudioClient,
    pub(super) event: Event,
    pub(super) channels: usize,
    pub(super) buffer_frames: u32,
    /// Whether the maker's or Windows' effects may change the sound of this stream.
    pub(super) processed: bool,
}

/// Opens a shared-mode stream on `device` in 32-bit float at `sample_rate`. Windows converts the
/// float stream to the mix rate with its own resampler; the channel count stays the mix's.
pub(super) fn open(
    device: &IMMDevice,
    sample_rate: u32,
    capture: bool,
) -> Result<Stream, MeasureError> {
    let Activated { client, raw } = activate(device, capture)?;
    let mix = mix_format(&client)?;
    let mask = if mix.mask != 0 {
        mix.mask
    } else {
        default_channel_mask(mix.channels)
    };
    let format = float_format(mix.channels as u16, sample_rate, mask);
    let event = Event::create()?;
    let flags = AUDCLNT_STREAMFLAGS_EVENTCALLBACK
        | AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM
        | AUDCLNT_STREAMFLAGS_SRC_DEFAULT_QUALITY;
    // SAFETY: `format` is a live WAVEFORMATEXTENSIBLE on this stack frame; Initialize copies it
    // before returning. Event-driven shared mode takes periodicity 0 and no session GUID.
    unsafe {
        client.Initialize(
            AUDCLNT_SHAREMODE_SHARED,
            flags,
            BUFFER_DURATION,
            0,
            (&raw const format).cast::<WAVEFORMATEX>(),
            None,
        )
    }
    .map_err(|error| stream_error(error.code().0 as u32, capture))?;
    // SAFETY: `event` is a live auto-reset event that outlives the client, which is dropped first.
    unsafe { client.SetEventHandle(event.raw()) }
        .map_err(|error| com_error("event handle", &error))?;
    // SAFETY: the client is initialised, so GetBufferSize writes one u32 and nothing else.
    let buffer_frames =
        unsafe { client.GetBufferSize() }.map_err(|error| com_error("buffer size", &error))?;
    Ok(Stream {
        client,
        event,
        channels: mix.channels as usize,
        buffer_frames,
        processed: !raw && !enhancements_off(device),
    })
}

fn float_format(channels: u16, sample_rate: u32, mask: u32) -> WAVEFORMATEXTENSIBLE {
    let block = u32::from(channels) * FLOAT_BYTES;
    WAVEFORMATEXTENSIBLE {
        Format: WAVEFORMATEX {
            wFormatTag: WAVE_FORMAT_EXTENSIBLE,
            nChannels: channels,
            nSamplesPerSec: sample_rate,
            nAvgBytesPerSec: sample_rate * block,
            nBlockAlign: block as u16,
            wBitsPerSample: FLOAT_BITS,
            cbSize: EXTENSIBLE_TAIL,
        },
        Samples: WAVEFORMATEXTENSIBLE_0 {
            wValidBitsPerSample: FLOAT_BITS,
        },
        dwChannelMask: mask,
        SubFormat: FLOAT_SUBTYPE,
    }
}

/// Registers the calling thread with MMCSS as "Pro Audio" until dropped. A failed
/// registration leaves the thread unregistered; the loops still run.
pub(super) struct Mmcss(Option<HANDLE>);

impl Mmcss {
    pub(super) fn enter() -> Self {
        let mut task = 0_u32;
        // SAFETY: the task name is a static NUL-terminated string; `task` is a live out parameter.
        let handle = unsafe { AvSetMmThreadCharacteristicsW(w!("Pro Audio"), &raw mut task) };
        Self(handle.ok())
    }
}

impl Drop for Mmcss {
    fn drop(&mut self) {
        if let Some(handle) = self.0.take() {
            // SAFETY: the handle came from AvSetMmThreadCharacteristicsW on this thread and is
            // reverted once, on the same thread.
            let _ = unsafe { AvRevertMmThreadCharacteristics(handle) };
        }
    }
}
