//! Endpoint queries for `nf-measure`: capture endpoints as input devices, the
//! default render endpoint and a render endpoint's channel count.

use super::com::{com_error, take_string, wide, Com};
use super::devices::{input_device, CaptureEndpoint};
use super::stream::{activate, mix_format};
use nf_measure::{InputDevice, MeasureError};
use windows::core::{Interface, PCWSTR};
use windows::Win32::Devices::FunctionDiscovery::{
    PKEY_Device_EnumeratorName, PKEY_Device_FriendlyName,
};
use windows::Win32::Foundation::PROPERTYKEY;
use windows::Win32::Media::Audio::{
    eCapture, eConsole, eRender, EDataFlow, IMMDevice, IMMDeviceEnumerator, IMMEndpoint,
    MMDeviceEnumerator, PKEY_AudioEndpoint_Disable_SysFx, DEVICE_STATE_ACTIVE,
};
use windows::Win32::Storage::EnhancedStorage::PKEY_Devices_AudioDevice_RawProcessingSupported;
use windows::Win32::System::Com::StructuredStorage::{
    PropVariantClear, PropVariantToBSTR, PropVariantToBoolean, PropVariantToUInt32, PROPVARIANT,
};
use windows::Win32::System::Com::{CoCreateInstance, CLSCTX_ALL, STGM_READ};

/// Every active capture endpoint, with its channels, rate, bus and default flag.
/// An endpoint whose format cannot be read is left out, so one broken device
/// does not hide the others.
pub fn list_input_devices() -> Result<Vec<InputDevice>, MeasureError> {
    let _com = Com::init();
    let enumerator = enumerator()?;
    let default = default_id(&enumerator, eCapture);
    // SAFETY: `enumerator` is live on this thread; the collection it returns is owned here.
    let collection = unsafe { enumerator.EnumAudioEndpoints(eCapture, DEVICE_STATE_ACTIVE) }
        .map_err(|error| com_error("endpoint list", &error))?;
    // SAFETY: GetCount writes one u32 through an out pointer on the live collection.
    let count =
        unsafe { collection.GetCount() }.map_err(|error| com_error("endpoint count", &error))?;
    let mut devices = Vec::with_capacity(count as usize);
    for index in 0..count {
        // SAFETY: `index` is below the count the same collection reported.
        let Ok(device) = (unsafe { collection.Item(index) }) else {
            continue;
        };
        let Ok(uid) = device_id(&device) else {
            continue;
        };
        let Ok(client) = activate(&device, true) else {
            continue;
        };
        let Ok(format) = mix_format(&client.client) else {
            continue;
        };
        let endpoint = CaptureEndpoint {
            name: string_property(&device, &PKEY_Device_FriendlyName)
                .unwrap_or_else(|| uid.clone()),
            enumerator: string_property(&device, &PKEY_Device_EnumeratorName).unwrap_or_default(),
            is_default: default.as_deref() == Some(uid.as_str()),
            channels: format.channels,
            sample_rate: format.sample_rate,
            uid,
        };
        devices.push(input_device(&endpoint));
    }
    Ok(devices)
}

/// The ID of the default render endpoint for the console role.
pub fn default_output_uid() -> Result<String, MeasureError> {
    let _com = Com::init();
    let enumerator = enumerator()?;
    default_id(&enumerator, eRender)
        .ok_or_else(|| MeasureError::Backend("no default output device".to_string()))
}

/// Channels in the mix format of the render endpoint `uid`.
pub fn output_channel_count(uid: &str) -> Result<u32, MeasureError> {
    let _com = Com::init();
    let enumerator = enumerator()?;
    let device = endpoint(&enumerator, uid, eRender, "output device not found")?;
    let client = activate(&device, false)?;
    Ok(mix_format(&client.client)?.channels)
}

/// The device enumerator. COM must already be initialised on this thread.
pub(super) fn enumerator() -> Result<IMMDeviceEnumerator, MeasureError> {
    // SAFETY: the documented MMDevice enumerator CLSID with its interface, on a thread where the
    // caller initialised COM. The returned interface is owned and released on drop.
    unsafe { CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL) }
        .map_err(|error| com_error("device enumerator", &error))
}

/// The endpoint with this ID when it is an active endpoint of `flow`. Any other
/// endpoint, a capture endpoint for a render request for instance, is reported as
/// `missing`, so a command can never open the wrong direction.
pub(super) fn endpoint(
    enumerator: &IMMDeviceEnumerator,
    uid: &str,
    flow: EDataFlow,
    missing: &str,
) -> Result<IMMDevice, MeasureError> {
    let id = wide(uid)?;
    // SAFETY: `id` is a NUL-terminated UTF-16 buffer that lives for the call. The returned device
    // is owned and released on drop.
    let device = unsafe { enumerator.GetDevice(PCWSTR(id.as_ptr())) }
        .map_err(|_| MeasureError::Backend(missing.to_string()))?;
    // SAFETY: every endpoint answers QueryInterface for IMMEndpoint; GetDataFlow writes one
    // EDataFlow through an out pointer. The temporary interface is released in the closure.
    let actual = unsafe {
        device
            .cast::<IMMEndpoint>()
            .and_then(|endpoint| endpoint.GetDataFlow())
    }
    .map_err(|error| com_error("endpoint direction", &error))?;
    if actual == flow {
        Ok(device)
    } else {
        Err(MeasureError::Backend(missing.to_string()))
    }
}

/// The ID of the default endpoint for `flow`, or `None` when there is none.
fn default_id(enumerator: &IMMDeviceEnumerator, flow: EDataFlow) -> Option<String> {
    // SAFETY: GetDefaultAudioEndpoint returns an owned device, released on drop.
    let device = unsafe { enumerator.GetDefaultAudioEndpoint(flow, eConsole) }.ok()?;
    device_id(&device).ok()
}

fn device_id(device: &IMMDevice) -> Result<String, MeasureError> {
    // SAFETY: GetId returns a string this call owns; take_string copies and frees it once.
    let raw = unsafe { device.GetId() }.map_err(|error| com_error("endpoint ID", &error))?;
    Ok(take_string(raw))
}

/// Whether the device's driver offers a raw stream: one without the maker's or Windows' effects.
pub(super) fn offers_raw(device: &IMMDevice) -> bool {
    let key = &PKEY_Devices_AudioDevice_RawProcessingSupported;
    let read = |value: &PROPVARIANT| {
        // SAFETY: PropVariantToBoolean only reads the live PROPVARIANT.
        unsafe { PropVariantToBoolean(value) }.is_ok_and(|raw| raw.as_bool())
    };
    property(device, key, read).unwrap_or(false)
}

/// Whether the user turned the device's audio enhancements off in the Windows sound settings.
pub(super) fn enhancements_off(device: &IMMDevice) -> bool {
    let read = |value: &PROPVARIANT| {
        // SAFETY: PropVariantToUInt32 only reads the live PROPVARIANT.
        unsafe { PropVariantToUInt32(value) }.is_ok_and(|disabled| disabled != 0)
    };
    property(device, &PKEY_AudioEndpoint_Disable_SysFx, read).unwrap_or(false)
}

/// A string property of the device, or `None` when Windows has no such value.
fn string_property(device: &IMMDevice, key: &PROPERTYKEY) -> Option<String> {
    let read = |value: &PROPVARIANT| {
        // SAFETY: PropVariantToBSTR copies from the live PROPVARIANT.
        let text = unsafe { PropVariantToBSTR(value) };
        text.ok().map(|text| text.to_string())
    };
    property(device, key, read).flatten()
}

/// Reads one property of the device. `None` when its property store cannot be read.
fn property<T>(
    device: &IMMDevice,
    key: &PROPERTYKEY,
    read: impl FnOnce(&PROPVARIANT) -> T,
) -> Option<T> {
    // SAFETY: OpenPropertyStore returns an owned store. GetValue fills a PROPVARIANT that `read`
    // only looks at; PropVariantClear then frees it once.
    unsafe {
        let store = device.OpenPropertyStore(STGM_READ).ok()?;
        let mut value = store.GetValue(key).ok()?;
        let result = read(&value);
        let _ = PropVariantClear(&mut value);
        Some(result)
    }
}
