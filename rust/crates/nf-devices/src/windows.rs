//! Windows backend: render endpoints through the Core Audio APIs
//! (MMDevice, IAudioClient for the shared-mode mix format, and
//! IAudioEndpointVolume for level and mute).
//!
//! Every call initialises COM on the calling thread and returns plain data,
//! so no COM object outlives the call that created it.

use crate::service::{AppMixer, DeviceBackend, DeviceMonitor};
mod names;
mod notifier;
mod sessions;

use notifier::{Control, Notifier, VolumeCallback};
use sessions::for_each_session;
pub use sessions::output_playing;

use crate::types::{
    AudioDevice, AudioProcess, DeviceError, DeviceEvent, DeviceKind, DeviceMute, DeviceVolume,
    OutputFormat, Platform, ProcessAudioCapability, Transport,
};
use std::sync::mpsc;
use std::thread;
use windows::core::{Interface, HRESULT, PCWSTR};
use windows::Win32::Devices::FunctionDiscovery::{
    PKEY_Device_EnumeratorName, PKEY_Device_FriendlyName,
};
use windows::Win32::Foundation::PROPERTYKEY;
use windows::Win32::Media::Audio::Endpoints::{IAudioEndpointVolume, IAudioEndpointVolumeCallback};
use windows::Win32::Media::Audio::{
    eConsole, eMultimedia, eRender, DigitalAudioDisplayDevice, ERole, IAudioClient, IMMDevice,
    IMMDeviceEnumerator, IMMEndpoint, IMMNotificationClient, MMDeviceEnumerator,
    PKEY_AudioEndpoint_FormFactor, DEVICE_STATE_ACTIVE, ENDPOINT_HARDWARE_SUPPORT_VOLUME,
};
use windows::Win32::System::Com::StructuredStorage::{
    PropVariantClear, PropVariantToBSTR, PropVariantToUInt32, PROPVARIANT,
};
use windows::Win32::System::Com::{
    CoCreateInstance, CoInitializeEx, CoTaskMemFree, CoUninitialize, CLSCTX_ALL,
    COINIT_MULTITHREADED, STGM_READ,
};

/// `HRESULT_FROM_WIN32(ERROR_NOT_FOUND)`, returned for an unknown endpoint ID
/// and when no default endpoint exists.
const E_NOTFOUND: HRESULT = HRESULT(0x8007_0490_u32 as i32);

const APP_MAX_LEVEL: u32 = 100;
const MIXER_DETAIL: &str = "Levels and mute use Windows' own volume mixer.";

/// Undocumented but long-stable interface Windows' own Sound settings and
/// every third-party output switcher use to change the default endpoint;
/// there is no public API for it.
mod policy {
    #![allow(non_snake_case)]
    #![expect(
        clippy::transmute_ptr_to_ptr,
        reason = "the `#[interface]` macro expands to a reference transmute"
    )]
    use windows::core::{interface, IUnknown, IUnknown_Vtbl, GUID, HRESULT, PCWSTR};
    use windows::Win32::Media::Audio::ERole;

    #[interface("f8679f50-850a-41cf-9c72-430f290290c8")]
    pub unsafe trait IPolicyConfig: IUnknown {
        // Never called: declared only so `SetDefaultEndpoint` lands in vtable slot 13.
        fn GetMixFormat(&self) -> HRESULT;
        fn GetDeviceFormat(&self) -> HRESULT;
        fn ResetDeviceFormat(&self) -> HRESULT;
        fn SetDeviceFormat(&self) -> HRESULT;
        fn GetProcessingPeriod(&self) -> HRESULT;
        fn SetProcessingPeriod(&self) -> HRESULT;
        fn GetShareMode(&self) -> HRESULT;
        fn SetShareMode(&self) -> HRESULT;
        fn GetPropertyValue(&self) -> HRESULT;
        fn SetPropertyValue(&self) -> HRESULT;
        pub fn SetDefaultEndpoint(&self, device: PCWSTR, role: ERole) -> HRESULT;
    }

    pub const POLICY_CONFIG_CLIENT: GUID = GUID::from_u128(0x870af99c_171d_4f9e_af0d_e63df40c2bc9);
}
use policy::{IPolicyConfig, POLICY_CONFIG_CLIENT};

#[derive(Clone, Copy, Debug, Default)]
pub struct WindowsBackend;

fn os(error: windows::core::Error) -> DeviceError {
    DeviceError::CoreAudio(error.message())
}

/// COM for the current thread. `RPC_E_CHANGED_MODE` (the thread is already
/// single-threaded) still leaves COM usable, but then this guard must not
/// uninitialise it.
struct Com(bool);

impl Com {
    fn init() -> Self {
        // SAFETY: CoInitializeEx takes no pointers and may be called on any thread. S_OK and
        // S_FALSE each add a reference that `Com::drop` balances. The error RPC_E_CHANGED_MODE adds
        // none, so the guard stores false and must not uninitialise.
        Self(unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) }.is_ok())
    }
}

impl Drop for Com {
    fn drop(&mut self) {
        if self.0 {
            // SAFETY: this guard holds a reference only when `init` succeeded on this thread.
            // `with_enumerator` drops every COM object before the guard, so this is the balanced
            // CoUninitialize.
            unsafe { CoUninitialize() };
        }
    }
}

/// Runs `body` with a device enumerator; every COM object it creates is
/// released before COM is uninitialised.
fn with_enumerator<T>(
    body: impl FnOnce(&IMMDeviceEnumerator) -> Result<T, DeviceError>,
) -> Result<T, DeviceError> {
    let _com = Com::init();
    // SAFETY: `_com` above initialised COM on this thread. CLSID MMDeviceEnumerator with IID
    // IMMDeviceEnumerator is the documented pair. The returned interface is owned and released on
    // drop.
    let enumerator: IMMDeviceEnumerator =
        unsafe { CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL) }.map_err(os)?;
    body(&enumerator)
}

fn wide(uid: &str) -> Result<Vec<u16>, DeviceError> {
    if uid.contains('\0') {
        return Err(DeviceError::Invalid(
            "device UID contains a NUL".to_string(),
        ));
    }
    Ok(uid.encode_utf16().chain([0]).collect())
}

/// The render endpoint with this ID. Capture endpoints count as not found so
/// an output command can never change a microphone.
fn render_device(enumerator: &IMMDeviceEnumerator, uid: &str) -> Result<IMMDevice, DeviceError> {
    let id = wide(uid)?;
    let not_found = || DeviceError::NotFound(uid.to_string());
    // SAFETY: `id` is a NUL-terminated UTF-16 buffer that stays alive for the call, as GetDevice's
    // LPCWSTR requires. A successful result is an owned IMMDevice, released on drop.
    let device = unsafe { enumerator.GetDevice(PCWSTR(id.as_ptr())) }.map_err(|error| {
        if error.code() == E_NOTFOUND {
            not_found()
        } else {
            os(error)
        }
    })?;
    // SAFETY: `device` is a live IMMDevice. Every endpoint supports QueryInterface for IMMEndpoint,
    // and GetDataFlow writes one EDataFlow through a valid out-pointer. The temporary IMMEndpoint
    // is released in the closure.
    let flow = unsafe {
        device
            .cast::<IMMEndpoint>()
            .and_then(|endpoint| endpoint.GetDataFlow())
    }
    .map_err(os)?;
    if flow == eRender {
        Ok(device)
    } else {
        Err(not_found())
    }
}

fn device_id(device: &IMMDevice) -> windows::core::Result<String> {
    // SAFETY: GetId returns a NUL-terminated string that the caller owns and must free with
    // CoTaskMemFree. It is copied into a String first, then freed exactly once, and the slice is
    // not used afterwards.
    unsafe {
        let raw = device.GetId()?;
        let id = String::from_utf16_lossy(raw.as_wide());
        CoTaskMemFree(Some(raw.0 as *const _));
        Ok(id)
    }
}

/// One property of the endpoint, converted by `read`.
fn property<T>(
    device: &IMMDevice,
    key: &PROPERTYKEY,
    read: impl FnOnce(&PROPVARIANT) -> windows::core::Result<T>,
) -> windows::core::Result<T> {
    // SAFETY: OpenPropertyStore returns an owned IPropertyStore. GetValue fills a PROPVARIANT that
    // `read` only borrows and copies from. PropVariantClear then frees `value`'s own allocation,
    // after the copy is made.
    unsafe {
        let store = device.OpenPropertyStore(STGM_READ)?;
        let mut value = store.GetValue(key)?;
        let copy = read(&value);
        let _ = PropVariantClear(&mut value);
        copy
    }
}

fn text(value: &PROPVARIANT) -> windows::core::Result<String> {
    // SAFETY: `value` is a live PROPVARIANT that is only read; the BSTR it copies into is owned.
    unsafe { PropVariantToBSTR(value) }.map(|text| text.to_string())
}

fn device_transport(device: &IMMDevice) -> Transport {
    let bus = property(device, &PKEY_Device_EnumeratorName, text).unwrap_or_default();
    // SAFETY: the PROPVARIANT is live and only read; the number is returned by value.
    let form = property(device, &PKEY_AudioEndpoint_FormFactor, |value| unsafe {
        PropVariantToUInt32(value)
    });
    let display = form.is_ok_and(|form| form == DigitalAudioDisplayDevice.0 as u32);
    Transport::from_windows_bus(&bus, display)
}

/// Channel count and sample rate of the shared-mode mix format.
fn mix_format(device: &IMMDevice) -> windows::core::Result<(u32, f64)> {
    // SAFETY: `client` is an owned IAudioClient, released on drop. GetMixFormat returns a
    // CoTaskMemAlloc'd WAVEFORMATEX that the caller must free. It is read unaligned as a plain
    // struct, freed exactly once and not used after.
    unsafe {
        let client: IAudioClient = device.Activate(CLSCTX_ALL, None)?;
        let format = client.GetMixFormat()?;
        let wave = format.read_unaligned();
        CoTaskMemFree(Some(format as *const _));
        Ok((u32::from(wave.nChannels), f64::from(wave.nSamplesPerSec)))
    }
}

fn endpoint_volume(device: &IMMDevice) -> windows::core::Result<IAudioEndpointVolume> {
    // SAFETY: Activate writes an owned IAudioEndpointVolume through its return value. `device` is
    // borrowed and alive for the call. CLSCTX_ALL with no activation parameters is the documented
    // form.
    unsafe { device.Activate(CLSCTX_ALL, None) }
}

/// Register `callback` on the current default render endpoint. Called on the
/// monitor's own thread, never from a notification callback.
fn register_endpoint_volume(
    enumerator: &IMMDeviceEnumerator,
    callback: &IAudioEndpointVolumeCallback,
) -> Option<IAudioEndpointVolume> {
    // SAFETY: `enumerator` is live on the monitor thread. GetDefaultAudioEndpoint returns an owned
    // IMMDevice; endpoint_volume activates its IAudioEndpointVolume. RegisterControlChangeNotify
    // keeps its own reference and the endpoint is live for the call.
    let device = unsafe { enumerator.GetDefaultAudioEndpoint(eRender, eConsole) }.ok()?;
    let endpoint = endpoint_volume(&device).ok()?;
    // SAFETY: `endpoint` is a live IAudioEndpointVolume on this thread and `callback` is a live
    // IAudioEndpointVolumeCallback. The endpoint keeps its own reference until the matching
    // UnregisterControlChangeNotify above.
    unsafe { endpoint.RegisterControlChangeNotify(callback) }.ok()?;
    Some(endpoint)
}

fn read_volume(endpoint: &IAudioEndpointVolume) -> windows::core::Result<DeviceVolume> {
    // SAFETY: `endpoint` is a live IAudioEndpointVolume on the MTA thread that activated it. The
    // getters write one f32 or one u32 each through out-pointers owned by the wrapper.
    unsafe {
        let level = endpoint.GetMasterVolumeLevelScalar()?;
        let hardware = endpoint.QueryHardwareSupport()? & ENDPOINT_HARDWARE_SUPPORT_VOLUME != 0;
        Ok(DeviceVolume {
            level: level.clamp(0.0, 1.0),
            // The endpoint volume is always settable; without a hardware
            // control the Windows audio engine applies it in software.
            writable: true,
            path: if hardware { "hardware" } else { "system" }.to_string(),
        })
    }
}

fn read_mute(endpoint: &IAudioEndpointVolume) -> windows::core::Result<DeviceMute> {
    Ok(DeviceMute {
        // SAFETY: `endpoint` is a live IAudioEndpointVolume. GetMute writes one BOOL through an
        // out-pointer owned by the wrapper.
        muted: unsafe { endpoint.GetMute() }?.as_bool(),
        writable: true,
    })
}

fn default_render_id(
    enumerator: &IMMDeviceEnumerator,
    role: ERole,
) -> Result<Option<String>, DeviceError> {
    // SAFETY: `enumerator` is live on this thread. GetDefaultAudioEndpoint returns an owned
    // IMMDevice, which device_id consumes. E_NOTFOUND (no default endpoint) is handled as None;
    // other errors are propagated.
    match unsafe { enumerator.GetDefaultAudioEndpoint(eRender, role) } {
        Ok(device) => device_id(&device).map(Some).map_err(os),
        Err(error) if error.code() == E_NOTFOUND => Ok(None),
        Err(error) => Err(os(error)),
    }
}

impl WindowsBackend {
    pub fn new() -> Self {
        Self
    }
}

impl DeviceBackend for WindowsBackend {
    fn platform(&self) -> Platform {
        Platform::Win
    }

    fn list_devices(&self) -> Result<Vec<AudioDevice>, DeviceError> {
        with_enumerator(|enumerator| {
            let default = default_render_id(enumerator, eConsole)?;
            // SAFETY: `enumerator` is live on this thread. EnumAudioEndpoints returns an owned
            // collection, released when this closure returns, before COM is uninitialised.
            let collection = unsafe { enumerator.EnumAudioEndpoints(eRender, DEVICE_STATE_ACTIVE) }
                .map_err(os)?;
            // SAFETY: GetCount writes one u32 through an out-pointer on the live collection.
            let count = unsafe { collection.GetCount() }.map_err(os)?;
            let mut devices = Vec::new();
            for index in 0..count {
                // SAFETY: index is below the count from GetCount on the same collection. Item
                // returns an owned IMMDevice, released at the end of this iteration.
                let device = unsafe { collection.Item(index) }.map_err(os)?;
                // An endpoint unplugged mid-enumeration fails here; skip it,
                // the monitor reports the removal.
                let (Ok(uid), Ok((channels, rate))) = (device_id(&device), mix_format(&device))
                else {
                    continue;
                };
                let endpoint = endpoint_volume(&device).ok();
                devices.push(AudioDevice {
                    name: property(&device, &PKEY_Device_FriendlyName, text)
                        .unwrap_or_else(|_| uid.clone()),
                    kind: DeviceKind::Output,
                    transport: device_transport(&device),
                    output_channels: channels,
                    input_channels: 0,
                    nominal_sample_rate: rate,
                    available_sample_rates: Vec::new(),
                    sample_rate_reason: None,
                    is_default_output: default.as_deref() == Some(uid.as_str()),
                    is_default_input: false,
                    alive: true,
                    volume: endpoint.as_ref().and_then(|e| read_volume(e).ok()),
                    mute: endpoint.as_ref().and_then(|e| read_mute(e).ok()),
                    uid,
                });
            }
            Ok(devices)
        })
    }

    fn default_output_uid(&self) -> Result<Option<String>, DeviceError> {
        with_enumerator(|enumerator| default_render_id(enumerator, eConsole))
    }

    fn set_default_output(&self, uid: &str) -> Result<(), DeviceError> {
        with_enumerator(|enumerator| {
            render_device(enumerator, uid)?;
            let id = wide(uid)?;
            // SAFETY: CoCreateInstance uses the documented PolicyConfigClient CLSID with the
            // IPolicyConfig IID named in the `let` type. Undocumented interface: the slot used
            // below (13, SetDefaultEndpoint) matches the declared method order in the `policy`
            // module, but nothing in the compiler checks that layout. The returned object is owned
            // and released on drop.
            let policy: IPolicyConfig =
                unsafe { CoCreateInstance(&POLICY_CONFIG_CLIENT, None, CLSCTX_ALL) }.map_err(os)?;
            // The same two roles Sound settings' "Set Default" changes; the
            // communications default stays where the user put it.
            for role in [eConsole, eMultimedia] {
                // Windows counts each call as a choice of the user and later prefers
                // this output, so a new route on the same output must not make one.
                if default_render_id(enumerator, role)?.as_deref() == Some(uid) {
                    continue;
                }
                // SAFETY: `policy` is a live IPolicyConfig. `id` is a NUL-terminated UTF-16 buffer
                // that lives for the call, and the role is a valid ERole. `render_device` above has
                // already confirmed this is a render endpoint, so the call cannot change a capture
                // device.
                unsafe { policy.SetDefaultEndpoint(PCWSTR(id.as_ptr()), role) }
                    .ok()
                    .map_err(os)?;
            }
            Ok(())
        })
    }

    fn get_volume(&self, uid: &str) -> Result<Option<DeviceVolume>, DeviceError> {
        with_enumerator(|enumerator| {
            let endpoint = endpoint_volume(&render_device(enumerator, uid)?).map_err(os)?;
            read_volume(&endpoint).map(Some).map_err(os)
        })
    }

    fn set_volume(&self, uid: &str, level: f32) -> Result<DeviceVolume, DeviceError> {
        if !level.is_finite() {
            return Err(DeviceError::Invalid(format!(
                "volume {level} is not a number"
            )));
        }
        with_enumerator(|enumerator| {
            let endpoint = endpoint_volume(&render_device(enumerator, uid)?).map_err(os)?;
            // SAFETY: `endpoint` is a live IAudioEndpointVolume. `level` is finite (checked above)
            // and clamped to 0..=1. The null event-context GUID is documented as allowed.
            unsafe { endpoint.SetMasterVolumeLevelScalar(level.clamp(0.0, 1.0), std::ptr::null()) }
                .map_err(os)?;
            read_volume(&endpoint).map_err(os)
        })
    }

    fn get_mute(&self, uid: &str) -> Result<Option<DeviceMute>, DeviceError> {
        with_enumerator(|enumerator| {
            let endpoint = endpoint_volume(&render_device(enumerator, uid)?).map_err(os)?;
            read_mute(&endpoint).map(Some).map_err(os)
        })
    }

    fn set_mute(&self, uid: &str, muted: bool) -> Result<DeviceMute, DeviceError> {
        with_enumerator(|enumerator| {
            let endpoint = endpoint_volume(&render_device(enumerator, uid)?).map_err(os)?;
            // SAFETY: `endpoint` is a live IAudioEndpointVolume. SetMute takes a BOOL and a null
            // event-context GUID, which is allowed.
            unsafe { endpoint.SetMute(muted, std::ptr::null()) }.map_err(os)?;
            read_mute(&endpoint).map_err(os)
        })
    }

    fn set_sample_rate(&self, _uid: &str, _rate: f64) -> Result<AudioDevice, DeviceError> {
        Err(DeviceError::Unsupported(
            "Windows sets the shared-mode sample rate in Sound settings (device properties, Advanced); Neutrafi cannot set it on Windows."
                .to_string(),
        ))
    }

    fn set_buffer_frames(&self, _uid: &str, _frames: u32) -> Result<OutputFormat, DeviceError> {
        Err(DeviceError::Unsupported(
            "Windows sets the buffer size. Change it in the device's Sound settings (Advanced)."
                .to_string(),
        ))
    }

    fn set_bit_depth(&self, _uid: &str, _bits: u32) -> Result<OutputFormat, DeviceError> {
        Err(DeviceError::Unsupported(
            "Windows sets the format the device receives. Change it in the device's Sound settings (Advanced)."
                .to_string(),
        ))
    }

    fn list_audio_processes(&self) -> Result<Vec<AudioProcess>, DeviceError> {
        with_enumerator(|enumerator| {
            let mut processes = Vec::new();
            for_each_session(enumerator, |session, _| {
                processes.push(AudioProcess {
                    pid: session.pid as i32,
                    bundle_id: session.identifier.clone(),
                    name: session.name.clone(),
                    running_output: session.active,
                    running_input: false,
                    object_id: 0,
                    level: Some(session.level),
                    muted: Some(session.muted),
                });
                Ok(())
            })?;
            Ok(processes)
        })
    }

    fn process_capability(&self) -> ProcessAudioCapability {
        ProcessAudioCapability::system_mixer(APP_MAX_LEVEL, MIXER_DETAIL)
    }

    fn app_mixer(&self) -> Option<&dyn AppMixer> {
        Some(self)
    }

    fn monitor(&self) -> Result<DeviceMonitor, DeviceError> {
        let (sender, receiver) = mpsc::channel();
        let (commands, command_events) = mpsc::channel::<Control>();
        let stop_commands = commands.clone();
        let (ready, started) = mpsc::channel();
        // A dedicated multithreaded-apartment thread owns the registration, so
        // no COM object has to cross threads. Endpoint-volume registration is
        // moved here too: Windows forbids doing it inside a notification
        // callback.
        let thread = thread::Builder::new()
            .name("nf-devices-mmdevice".to_string())
            .spawn(move || {
                let result = with_enumerator(|enumerator| {
                    let client: IMMNotificationClient = Notifier(commands.clone()).into();
                    // SAFETY: `client` is a COM object this closure owns, and `enumerator` is live
                    // on this thread. Windows keeps its own reference until Unregister below.
                    // Callbacks may arrive on other threads; Notifier holds only an mpsc::Sender,
                    // which is Send and Sync.
                    unsafe { enumerator.RegisterEndpointNotificationCallback(&client) }
                        .map_err(os)?;
                    let volume_callback: IAudioEndpointVolumeCallback =
                        VolumeCallback(commands.clone()).into();
                    let mut endpoint = register_endpoint_volume(enumerator, &volume_callback);
                    let _ = ready.send(Ok(()));
                    loop {
                        match command_events.recv() {
                            Ok(Control::Event(DeviceEvent::DefaultOutput)) => {
                                if let Some(old) = endpoint.take() {
                                    // SAFETY: `old` is the endpoint registered above on this
                                    // thread, and `volume_callback` is the object given to it.
                                    let _ = unsafe {
                                        old.UnregisterControlChangeNotify(&volume_callback)
                                    };
                                }
                                endpoint = register_endpoint_volume(enumerator, &volume_callback);
                                let _ = sender.send(DeviceEvent::DefaultOutput);
                            }
                            Ok(Control::Event(event)) => {
                                let _ = sender.send(event);
                            }
                            Ok(Control::Stop) | Err(_) => break,
                        }
                    }
                    if let Some(old) = endpoint.take() {
                        // SAFETY: `old` is the endpoint registered above on this thread, and
                        // `volume_callback` is the object given to it.
                        let _ = unsafe { old.UnregisterControlChangeNotify(&volume_callback) };
                    }
                    // SAFETY: this undoes the registration made above on the same enumerator and
                    // thread. The register call only reaches here on success, and `client` is still
                    // alive, since it drops after this expression.
                    unsafe { enumerator.UnregisterEndpointNotificationCallback(&client) }
                        .map_err(os)
                });
                if let Err(error) = result {
                    let _ = ready.send(Err(error));
                }
            })
            .map_err(|error| {
                DeviceError::Io(format!("cannot start the device monitor: {error}"))
            })?;
        started
            .recv()
            .map_err(|_| DeviceError::Io("the device monitor thread stopped".to_string()))??;
        Ok(DeviceMonitor::new(receiver, move || {
            let _ = stop_commands.send(Control::Stop);
            let _ = thread.join();
        }))
    }
}

#[cfg(test)]
mod tests;
