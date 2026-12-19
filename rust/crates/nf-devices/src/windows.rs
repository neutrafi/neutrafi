//! Windows backend: render endpoints through the Core Audio APIs
//! (MMDevice, IAudioClient for the shared-mode mix format, and
//! IAudioEndpointVolume for level and mute).
//!
//! Every call initialises COM on the calling thread and returns plain data,
//! so no COM object outlives the call that created it.

use crate::service::{AppMixer, DeviceBackend, DeviceMonitor};
use crate::types::{
    AudioDevice, AudioProcess, DeviceError, DeviceEvent, DeviceKind, DeviceMute, DeviceVolume,
    Platform, ProcessAudioCapability, Transport,
};
use std::collections::BTreeMap;
use std::sync::mpsc;
use std::thread;
use windows::core::{implement, Interface, HRESULT, PCWSTR, PWSTR};
use windows::Win32::Devices::FunctionDiscovery::PKEY_Device_FriendlyName;
use windows::Win32::Foundation::{CloseHandle, HANDLE, PROPERTYKEY, S_OK};
use windows::Win32::Media::Audio::Endpoints::{IAudioEndpointVolume, IAudioMeterInformation};
use windows::Win32::Media::Audio::{
    eCapture, eConsole, eMultimedia, eRender, AudioSessionStateActive, AudioSessionStateExpired,
    EDataFlow, ERole, IAudioClient, IAudioSessionControl, IAudioSessionControl2,
    IAudioSessionManager2, IMMDevice, IMMDeviceEnumerator, IMMEndpoint, IMMNotificationClient,
    IMMNotificationClient_Impl, ISimpleAudioVolume, MMDeviceEnumerator, DEVICE_STATE,
    DEVICE_STATE_ACTIVE, ENDPOINT_HARDWARE_SUPPORT_VOLUME,
};
use windows::Win32::Storage::FileSystem::{
    GetFileVersionInfoSizeW, GetFileVersionInfoW, VerQueryValueW,
};
use windows::Win32::System::Com::StructuredStorage::{PropVariantClear, PropVariantToBSTR};
use windows::Win32::System::Com::{
    CoCreateInstance, CoInitializeEx, CoTaskMemFree, CoUninitialize, CLSCTX_ALL,
    COINIT_MULTITHREADED, STGM_READ,
};
use windows::Win32::System::Threading::{
    OpenProcess, QueryFullProcessImageNameW, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION,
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

fn friendly_name(device: &IMMDevice) -> windows::core::Result<String> {
    // SAFETY: OpenPropertyStore returns an owned IPropertyStore. GetValue fills a PROPVARIANT that
    // PropVariantToBSTR only reads: it copies the text into a BSTR, which is converted to a String.
    // PropVariantClear then frees `value`'s own allocation, after the copy is no longer needed.
    unsafe {
        let store = device.OpenPropertyStore(STGM_READ)?;
        let mut value = store.GetValue(&PKEY_Device_FriendlyName)?;
        let name = PropVariantToBSTR(&value).map(|text| text.to_string());
        let _ = PropVariantClear(&mut value);
        name
    }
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

fn utf16z(text: &str) -> Vec<u16> {
    text.encode_utf16().chain([0]).collect()
}

fn take_wide(raw: PWSTR) -> String {
    if raw.0.is_null() {
        return String::new();
    }
    // SAFETY: `raw` is non-null, checked above. Per GetDisplayName's contract it points to a
    // NUL-terminated string that stays valid until the CoTaskMemFree below. The slice is read only
    // before that free.
    let text = unsafe { raw.as_wide() };
    let text = String::from_utf16_lossy(text);
    // SAFETY: `raw` was returned by a COM call that transfers ownership of a CoTaskMemAlloc'd
    // buffer to the caller, so it is freed exactly once here. The borrowed slice above is no longer
    // used.
    unsafe { CoTaskMemFree(Some(raw.0 as *const _)) };
    text
}

fn session_display_name(control: &IAudioSessionControl) -> Option<String> {
    // SAFETY: `control` is a live IAudioSessionControl. GetDisplayName returns an owned PWSTR, or
    // fails and allocates nothing. take_wide takes ownership of a successful result.
    let raw = unsafe { control.GetDisplayName() }.ok()?;
    let text = take_wide(raw);
    let text = text.trim();
    (!text.is_empty() && !text.starts_with('@')).then(|| text.to_string())
}

fn file_name(path: &str) -> Option<&str> {
    let name = path.rsplit(['\\', '/']).next().unwrap_or(path);
    (!name.is_empty()).then_some(name)
}

fn without_exe(file: &str) -> &str {
    if file.len() >= 4
        && file
            .get(file.len() - 4..)
            .is_some_and(|suffix| suffix.eq_ignore_ascii_case(".exe"))
    {
        &file[..file.len() - 4]
    } else {
        file
    }
}

fn file_description(path: &str) -> Option<String> {
    let path = utf16z(path);
    // SAFETY: `path` and the keys are NUL-terminated buffers that live for their calls.
    // GetFileVersionInfoW writes at most `size` bytes into `data`, which holds ceil(size/4) u32s,
    // so the buffer is large enough. VerQueryValueW returns pointers into `data`, which is not
    // changed here. The translation table is read as u32 pairs within the length reported (version
    // resources are DWORD-aligned), and the description is read as at most `text_len` UTF-16 units,
    // stopping at NUL. Null pointers are rejected before any read.
    unsafe {
        let size = GetFileVersionInfoSizeW(PCWSTR(path.as_ptr()), None);
        if size == 0 {
            return None;
        }
        // `u32` units, because the translation table is read as `u32` pairs.
        let mut data = vec![0u32; (size as usize).div_ceil(4)];
        if GetFileVersionInfoW(PCWSTR(path.as_ptr()), None, size, data.as_mut_ptr().cast()).is_err()
        {
            return None;
        }
        let mut translations = Vec::new();
        let translation_key = utf16z("\\VarFileInfo\\Translation");
        let mut block: *mut core::ffi::c_void = std::ptr::null_mut();
        let mut len = 0u32;
        if VerQueryValueW(
            data.as_ptr().cast(),
            PCWSTR(translation_key.as_ptr()),
            &mut block,
            &mut len,
        )
        .as_bool()
            && !block.is_null()
        {
            let pairs = std::slice::from_raw_parts(block.cast::<u32>(), len as usize / 4);
            for pair in pairs {
                // Low word language, high word code page.
                translations.push(((pair & 0xffff) as u16, (pair >> 16) as u16));
            }
        }
        if translations.is_empty() {
            translations.push((0x0409, 0x04b0));
        }
        for (language, codepage) in translations {
            let key = utf16z(&format!(
                "\\StringFileInfo\\{language:04x}{codepage:04x}\\FileDescription"
            ));
            let mut text_ptr: *mut core::ffi::c_void = std::ptr::null_mut();
            let mut text_len = 0u32;
            if VerQueryValueW(
                data.as_ptr().cast(),
                PCWSTR(key.as_ptr()),
                &mut text_ptr,
                &mut text_len,
            )
            .as_bool()
                && !text_ptr.is_null()
            {
                let units = text_ptr.cast::<u16>();
                let mut chars = Vec::new();
                for index in 0..text_len as usize {
                    let unit = *units.add(index);
                    if unit == 0 {
                        break;
                    }
                    chars.push(unit);
                }
                let text = String::from_utf16_lossy(&chars);
                let text = text.trim();
                if !text.is_empty() {
                    return Some(text.to_string());
                }
            }
        }
        None
    }
}

struct ProcessHandle(HANDLE);

impl Drop for ProcessHandle {
    fn drop(&mut self) {
        // SAFETY: the handle came from a successful OpenProcess. This Drop is its only close, so it
        // is closed exactly once and never used after.
        unsafe {
            let _ = CloseHandle(self.0);
        }
    }
}

fn process_exe(pid: u32) -> Option<String> {
    // SAFETY: OpenProcess takes no pointers and accepts any pid. Failure returns Err, which
    // `.ok()?` turns into None. On success the handle is owned by ProcessHandle, which closes it.
    let raw = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) }.ok()?;
    let handle = ProcessHandle(raw);
    let mut buffer = vec![0u16; 32768];
    let mut size = buffer.len() as u32;
    // SAFETY: `handle` is open with PROCESS_QUERY_LIMITED_INFORMATION, which this query needs.
    // `buffer` has 32768 units, and `size` is set to that capacity, as lpdwSize requires. On
    // success `size` is the number of units written, so `buffer[..size]` is in bounds.
    unsafe {
        QueryFullProcessImageNameW(
            handle.0,
            PROCESS_NAME_WIN32,
            PWSTR(buffer.as_mut_ptr()),
            &mut size,
        )
    }
    .ok()?;
    Some(String::from_utf16_lossy(&buffer[..size as usize]))
}

struct SessionInfo {
    identifier: String,
    name: String,
    pid: u32,
    active: bool,
    level: u32,
    muted: bool,
    peak: f32,
}

/// Visits every live session on every active render endpoint.
fn for_each_session(
    enumerator: &IMMDeviceEnumerator,
    mut visit: impl FnMut(&SessionInfo, &ISimpleAudioVolume) -> Result<(), DeviceError>,
) -> Result<(), DeviceError> {
    // SAFETY: `enumerator` is live on this thread. EnumAudioEndpoints returns an owned collection.
    // The collection, devices, managers, enumerators and sessions made in this function are
    // released before it returns, and before the caller uninitialises COM.
    let collection =
        unsafe { enumerator.EnumAudioEndpoints(eRender, DEVICE_STATE_ACTIVE) }.map_err(os)?;
    // SAFETY: GetCount writes one u32 through an out-pointer on the live collection.
    let endpoint_count = unsafe { collection.GetCount() }.map_err(os)?;
    for endpoint_index in 0..endpoint_count {
        // SAFETY: index is below the count from GetCount on the same collection. Item returns an
        // owned IMMDevice, and a failure is skipped by the `let ... else`.
        let Ok(device) = (unsafe { collection.Item(endpoint_index) }) else {
            continue;
        };
        // SAFETY: `device` is a live IMMDevice. Activate with CLSCTX_ALL and no activation
        // parameters writes an owned IAudioSessionManager2. It is released at the end of this
        // iteration.
        let Ok(manager) = (unsafe { device.Activate::<IAudioSessionManager2>(CLSCTX_ALL, None) })
        else {
            continue;
        };
        // SAFETY: `manager` is live. GetSessionEnumerator writes an owned enumerator through an
        // out-pointer.
        let Ok(sessions) = (unsafe { manager.GetSessionEnumerator() }) else {
            continue;
        };
        // SAFETY: `sessions` is live. GetCount writes one count through an out-pointer.
        let Ok(count) = (unsafe { sessions.GetCount() }) else {
            continue;
        };
        for session_index in 0..count {
            // SAFETY: index is in 0..count from the same enumerator, so it is in range. GetSession
            // returns an owned IAudioSessionControl.
            let Ok(control) = (unsafe { sessions.GetSession(session_index) }) else {
                continue;
            };
            let Ok(control2) = control.cast::<IAudioSessionControl2>() else {
                continue;
            };
            // SAFETY: `control2` is a live IAudioSessionControl2 from QueryInterface above.
            // IsSystemSoundsSession takes no pointers and returns an HRESULT.
            if unsafe { control2.IsSystemSoundsSession() } == S_OK {
                continue;
            }
            // SAFETY: `control` is live. GetState writes one AudioSessionState through an
            // out-pointer.
            let Ok(state) = (unsafe { control.GetState() }) else {
                continue;
            };
            if state == AudioSessionStateExpired {
                continue;
            }
            // SAFETY: `control2` is live. GetProcessId writes one u32 through an out-pointer. A
            // zero pid or our own pid is skipped next.
            let Ok(pid) = (unsafe { control2.GetProcessId() }) else {
                continue;
            };
            if pid == 0 || pid == std::process::id() {
                continue;
            }
            let Some(path) = process_exe(pid) else {
                continue;
            };
            let Some(identifier) = file_name(&path) else {
                continue;
            };
            // SAFETY: `control` is a live IAudioSessionControl. The meter comes from QueryInterface
            // and its GetPeakValue (in the closure below) writes one f32 through an out-pointer. A
            // failed cast or call falls back to 0.0.
            let peak = control
                .cast::<IAudioMeterInformation>()
                .ok()
                .and_then(|meter| unsafe { meter.GetPeakValue() }.ok())
                .unwrap_or(0.0);
            let Ok(volume) = control.cast::<ISimpleAudioVolume>() else {
                continue;
            };
            // SAFETY: `control` gave us a live ISimpleAudioVolume (`volume`). GetMasterVolume
            // writes one f32 through an out-pointer.
            let Ok(master) = (unsafe { volume.GetMasterVolume() }) else {
                continue;
            };
            // SAFETY: `volume` is live. GetMute writes one BOOL through an out-pointer.
            let Ok(muted) = (unsafe { volume.GetMute() }) else {
                continue;
            };
            let name = session_display_name(&control)
                .or_else(|| file_description(&path))
                .unwrap_or_else(|| without_exe(identifier).to_string());
            let info = SessionInfo {
                identifier: identifier.to_string(),
                name,
                pid,
                active: state == AudioSessionStateActive,
                level: (master.clamp(0.0, 1.0) * 100.0).round() as u32,
                muted: muted.as_bool(),
                peak,
            };
            visit(&info, &volume)?;
        }
    }
    Ok(())
}

fn default_render_id(enumerator: &IMMDeviceEnumerator) -> Result<Option<String>, DeviceError> {
    // SAFETY: `enumerator` is live on this thread. GetDefaultAudioEndpoint returns an owned
    // IMMDevice, which device_id consumes. E_NOTFOUND (no default endpoint) is handled as None;
    // other errors are propagated.
    match unsafe { enumerator.GetDefaultAudioEndpoint(eRender, eConsole) } {
        Ok(device) => device_id(&device).map(Some).map_err(os),
        Err(error) if error.code() == E_NOTFOUND => Ok(None),
        Err(error) => Err(os(error)),
    }
}

impl WindowsBackend {
    pub fn new() -> Self {
        Self
    }

    fn update_app(
        &self,
        app: &str,
        apply: impl Fn(&ISimpleAudioVolume) -> windows::core::Result<()>,
    ) -> Result<(), DeviceError> {
        with_enumerator(|enumerator| {
            let mut matched = 0usize;
            let mut succeeded = 0usize;
            let mut last_error = None;
            for_each_session(enumerator, |session, volume| {
                if !session.identifier.eq_ignore_ascii_case(app) {
                    return Ok(());
                }
                matched += 1;
                match apply(volume) {
                    Ok(()) => succeeded += 1,
                    Err(error) => last_error = Some(os(error)),
                }
                Ok(())
            })?;
            if matched == 0 {
                return Err(DeviceError::AppNotFound(app.to_string()));
            }
            if succeeded == 0 {
                return Err(last_error.unwrap_or_else(|| DeviceError::AppNotFound(app.to_string())));
            }
            Ok(())
        })
    }
}

impl DeviceBackend for WindowsBackend {
    fn platform(&self) -> Platform {
        Platform::Win
    }

    fn list_devices(&self) -> Result<Vec<AudioDevice>, DeviceError> {
        with_enumerator(|enumerator| {
            let default = default_render_id(enumerator)?;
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
                    name: friendly_name(&device).unwrap_or_else(|_| uid.clone()),
                    kind: DeviceKind::Output,
                    transport: Transport::Unknown,
                    output_channels: channels,
                    input_channels: 0,
                    nominal_sample_rate: rate,
                    available_sample_rates: Vec::new(),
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
        with_enumerator(default_render_id)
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
        let (stop, stopped) = mpsc::channel::<()>();
        let (ready, started) = mpsc::channel();
        // A dedicated multithreaded-apartment thread owns the registration, so
        // no COM object has to cross threads.
        let thread = thread::Builder::new()
            .name("nf-devices-mmdevice".to_string())
            .spawn(move || {
                let result = with_enumerator(|enumerator| {
                    let client: IMMNotificationClient = Notifier(sender).into();
                    // SAFETY: `client` is a COM object this closure owns, and `enumerator` is live
                    // on this thread. Windows keeps its own reference until Unregister below.
                    // Callbacks may arrive on other threads; Notifier holds only an mpsc::Sender,
                    // which is Send and Sync.
                    unsafe { enumerator.RegisterEndpointNotificationCallback(&client) }
                        .map_err(os)?;
                    let _ = ready.send(Ok(()));
                    let _ = stopped.recv();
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
            let _ = stop.send(());
            let _ = thread.join();
        }))
    }
}

impl AppMixer for WindowsBackend {
    fn app_activity(&self) -> Result<Vec<(String, u32)>, DeviceError> {
        with_enumerator(|enumerator| {
            let mut peaks = BTreeMap::new();
            for_each_session(enumerator, |session, _| {
                let percent = (session.peak.clamp(0.0, 1.0) * 100.0).round() as u32;
                let entry = peaks
                    .entry(session.identifier.to_lowercase())
                    .or_insert(0_u32);
                *entry = (*entry).max(percent);
                Ok(())
            })?;
            Ok(peaks.into_iter().collect())
        })
    }

    fn set_app_level(&self, app: &str, percent: u32) -> Result<(), DeviceError> {
        let level = f32::from(percent.min(APP_MAX_LEVEL) as u16) / 100.0;
        // SAFETY: `volume` is the live ISimpleAudioVolume that for_each_session passes for the
        // current session. `level` is in 0..=1 (percent is capped at APP_MAX_LEVEL above). The null
        // event-context GUID is allowed.
        self.update_app(app, |volume| unsafe {
            volume.SetMasterVolume(level, std::ptr::null())
        })
    }

    fn set_app_mute(&self, app: &str, muted: bool) -> Result<(), DeviceError> {
        // SAFETY: `volume` is the live ISimpleAudioVolume passed for the current session. SetMute
        // takes a BOOL and a null event-context GUID.
        self.update_app(app, |volume| unsafe {
            volume.SetMute(muted, std::ptr::null())
        })
    }
}

/// Forwards endpoint notifications into the monitor channel. Windows calls it
/// on its own threads; `Sender` is `Sync`, so no lock is needed.
#[implement(IMMNotificationClient)]
struct Notifier(mpsc::Sender<DeviceEvent>);

impl IMMNotificationClient_Impl for Notifier_Impl {
    fn OnDeviceStateChanged(
        &self,
        _id: &PCWSTR,
        _state: DEVICE_STATE,
    ) -> windows::core::Result<()> {
        let _ = self.0.send(DeviceEvent::Devices);
        Ok(())
    }

    fn OnDeviceAdded(&self, _id: &PCWSTR) -> windows::core::Result<()> {
        let _ = self.0.send(DeviceEvent::Devices);
        Ok(())
    }

    fn OnDeviceRemoved(&self, _id: &PCWSTR) -> windows::core::Result<()> {
        let _ = self.0.send(DeviceEvent::Devices);
        Ok(())
    }

    fn OnDefaultDeviceChanged(
        &self,
        flow: EDataFlow,
        role: ERole,
        _id: &PCWSTR,
    ) -> windows::core::Result<()> {
        // Windows fires once per role; report the console role only.
        let event = match flow {
            _ if role != eConsole => None,
            flow if flow == eRender => Some(DeviceEvent::DefaultOutput),
            flow if flow == eCapture => Some(DeviceEvent::DefaultInput),
            _ => None,
        };
        if let Some(event) = event {
            let _ = self.0.send(event);
        }
        Ok(())
    }

    fn OnPropertyValueChanged(
        &self,
        _id: &PCWSTR,
        _key: &PROPERTYKEY,
    ) -> windows::core::Result<()> {
        // Fires for many unrelated properties; device list refreshes come from the calls above.
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn windows_backend_lists_outputs_or_skips_cleanly() {
        let backend = WindowsBackend::new();
        match backend.list_devices() {
            Ok(devices) => {
                eprintln!("Windows reported {} render endpoints", devices.len());
                assert!(devices
                    .iter()
                    .all(|device| device.is_output() && !device.uid.is_empty()));
                assert!(
                    devices
                        .iter()
                        .filter(|device| device.is_default_output)
                        .count()
                        <= 1
                );
            }
            // Headless CI runners may have no audio service.
            Err(error) => eprintln!("skipping endpoint list: {error}"),
        }
    }

    #[test]
    fn unknown_endpoint_is_not_found() {
        match WindowsBackend::new()
            .get_volume("{0.0.0.00000000}.{00000000-0000-0000-0000-000000000000}")
        {
            Err(DeviceError::NotFound(_)) => {}
            Err(error) => eprintln!("skipping: {error}"),
            Ok(volume) => panic!("a made-up endpoint returned {volume:?}"),
        }
    }

    #[test]
    fn per_app_audio_uses_the_windows_mixer() {
        let backend = WindowsBackend::new();
        let capability = backend.process_capability();
        assert!(capability.system_mixer && capability.list_processes);
        assert!(capability.per_app_volume && capability.per_app_mute);
        assert_eq!(capability.max_level, 100);
        assert!(!capability.exclusions && !capability.ducking);
    }
}
