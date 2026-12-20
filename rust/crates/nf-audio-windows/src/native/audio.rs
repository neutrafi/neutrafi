//! Render outputs (MMDevice) and the audio services (Service Control Manager).
//! The effect's DLL is loaded by `audiodg.exe`, which `audiosrv` hosts, so the
//! services are restarted when the effect changes.

use crate::error::{EffectError, Result};
use crate::host::{DeviceState, Output};
use crate::ids::AUDIO_SERVICES;
use std::time::{Duration, Instant};
use windows::core::PCWSTR;
use windows::Win32::Devices::FunctionDiscovery::PKEY_Device_FriendlyName;
use windows::Win32::Foundation::{ERROR_SERVICE_ALREADY_RUNNING, ERROR_SERVICE_NOT_ACTIVE};
use windows::Win32::Media::Audio::{
    eRender, IMMDevice, IMMDeviceEnumerator, MMDeviceEnumerator, DEVICE_STATE, DEVICE_STATE_ACTIVE,
    DEVICE_STATE_UNPLUGGED,
};
use windows::Win32::System::Com::StructuredStorage::{PropVariantClear, PropVariantToBSTR};
use windows::Win32::System::Com::{
    CoCreateInstance, CoInitializeEx, CoTaskMemFree, CoUninitialize, CLSCTX_ALL,
    COINIT_MULTITHREADED, STGM_READ,
};
use windows::Win32::System::Services::{
    CloseServiceHandle, ControlService, OpenSCManagerW, OpenServiceW, QueryServiceStatusEx,
    StartServiceW, SC_HANDLE, SC_MANAGER_CONNECT, SC_STATUS_PROCESS_INFO, SERVICE_CONTROL_STOP,
    SERVICE_QUERY_STATUS, SERVICE_RUNNING, SERVICE_START, SERVICE_STATUS,
    SERVICE_STATUS_CURRENT_STATE, SERVICE_STATUS_PROCESS, SERVICE_STOP, SERVICE_STOPPED,
};

/// How long to wait for a service to reach the state asked for.
const SERVICE_WAIT: Duration = Duration::from_secs(30);
const POLL_INTERVAL: Duration = Duration::from_millis(300);

/// COM initialised on this thread, uninitialised when dropped. Not set when COM refused the mode.
struct Com(bool);

impl Com {
    fn init() -> Self {
        // SAFETY: CoInitializeEx takes no pointers. A success (S_OK or S_FALSE) is paired with
        // CoUninitialize in Drop; a failure (a different apartment already set) is not.
        let started = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) }.is_ok();
        Self(started)
    }
}

impl Drop for Com {
    fn drop(&mut self) {
        if self.0 {
            // SAFETY: paired with the successful CoInitializeEx in `init`, on the same thread.
            unsafe { CoUninitialize() };
        }
    }
}

fn audio_error(op: &'static str, error: impl std::fmt::Display) -> EffectError {
    EffectError::Service {
        op,
        message: error.to_string(),
    }
}

/// Every active and unplugged render output, with its friendly name.
pub fn render_outputs() -> Result<Vec<Output>> {
    let _com = Com::init();
    // SAFETY: the documented MMDevice enumerator CLSID, on a thread COM was initialised on above.
    let enumerator: IMMDeviceEnumerator =
        unsafe { CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL) }
            .map_err(|e| audio_error("enumerate", e))?;
    let states = DEVICE_STATE(DEVICE_STATE_ACTIVE.0 | DEVICE_STATE_UNPLUGGED.0);
    // SAFETY: `enumerator` is live on this thread; the call returns an owned collection.
    let collection = unsafe { enumerator.EnumAudioEndpoints(eRender, states) }
        .map_err(|e| audio_error("enumerate", e))?;
    // SAFETY: `collection` is live; GetCount has no pointer arguments.
    let count = unsafe { collection.GetCount() }.map_err(|e| audio_error("enumerate", e))?;
    let mut outputs = Vec::new();
    for index in 0..count {
        // SAFETY: `index` is below the count the collection reported.
        let device = unsafe { collection.Item(index) }.map_err(|e| audio_error("enumerate", e))?;
        let Some(state) = device_state(&device)? else {
            continue;
        };
        let id = device_id(&device)?;
        let name = friendly_name(&device).unwrap_or_else(|_| id.clone());
        outputs.push(Output { id, name, state });
    }
    Ok(outputs)
}

/// Active or unplugged. Disabled and not-present outputs are not listed.
fn device_state(device: &IMMDevice) -> Result<Option<DeviceState>> {
    // SAFETY: `device` is a live endpoint; GetState has no pointer arguments.
    let state: DEVICE_STATE =
        unsafe { device.GetState() }.map_err(|e| audio_error("enumerate", e))?;
    Ok(if state == DEVICE_STATE_ACTIVE {
        Some(DeviceState::Active)
    } else if state == DEVICE_STATE_UNPLUGGED {
        Some(DeviceState::Unplugged)
    } else {
        None
    })
}

fn device_id(device: &IMMDevice) -> Result<String> {
    // SAFETY: GetId allocates the string. It is copied out and freed with CoTaskMemFree exactly once.
    unsafe {
        let raw = device.GetId().map_err(|e| audio_error("enumerate", e))?;
        let text = raw.as_wide().to_vec();
        CoTaskMemFree(Some(raw.0.cast_const().cast()));
        String::from_utf16(&text).map_err(|e| audio_error("enumerate", e))
    }
}

fn friendly_name(device: &IMMDevice) -> Result<String> {
    // SAFETY: OpenPropertyStore returns an owned store. GetValue fills a PROPVARIANT that
    // PropVariantToBSTR only reads; PropVariantClear then frees it, after the name is copied out.
    unsafe {
        let store = device
            .OpenPropertyStore(STGM_READ)
            .map_err(|e| audio_error("name", e))?;
        let mut value = store
            .GetValue(&PKEY_Device_FriendlyName)
            .map_err(|e| audio_error("name", e))?;
        let name = PropVariantToBSTR(&value).map(|text| text.to_string());
        let _ = PropVariantClear(&mut value);
        name.map_err(|e| audio_error("name", e))
    }
}

/// Stops `audiosrv`, then `AudioEndpointBuilder`: the reverse of the start order.
pub fn stop_services() -> Result<()> {
    for name in AUDIO_SERVICES.iter().rev() {
        stop_service(name)?;
    }
    Ok(())
}

/// Starts `AudioEndpointBuilder`, then `audiosrv`.
pub fn start_services() -> Result<()> {
    for name in AUDIO_SERVICES {
        start_service(name)?;
    }
    Ok(())
}

fn stop_service(name: &str) -> Result<()> {
    let manager = open_manager()?;
    let service = open_service(&manager, name, SERVICE_STOP | SERVICE_QUERY_STATUS)?;
    if state_of(&service, name)? == SERVICE_STOPPED {
        return Ok(());
    }
    let mut status = SERVICE_STATUS::default();
    // SAFETY: `service` is open for STOP; `status` is a live structure for the call to fill.
    match unsafe { ControlService(service.0, SERVICE_CONTROL_STOP, &raw mut status) } {
        Ok(()) => {}
        Err(error) if error.code() == ERROR_SERVICE_NOT_ACTIVE.to_hresult() => {}
        Err(error) => return Err(audio_error("stop", format!("{name}: {error}"))),
    }
    wait_for_state(&service, name, SERVICE_STOPPED)
}

fn start_service(name: &str) -> Result<()> {
    let manager = open_manager()?;
    let service = open_service(&manager, name, SERVICE_START | SERVICE_QUERY_STATUS)?;
    if state_of(&service, name)? == SERVICE_RUNNING {
        return Ok(());
    }
    // SAFETY: `service` is open for START; no start arguments are passed.
    match unsafe { StartServiceW(service.0, None) } {
        Ok(()) => {}
        Err(error) if error.code() == ERROR_SERVICE_ALREADY_RUNNING.to_hresult() => {}
        Err(error) => return Err(audio_error("start", format!("{name}: {error}"))),
    }
    wait_for_state(&service, name, SERVICE_RUNNING)
}

/// A service-control handle, closed when dropped.
struct ScHandle(SC_HANDLE);

impl Drop for ScHandle {
    fn drop(&mut self) {
        // SAFETY: the handle came from OpenSCManagerW or OpenServiceW and is closed only here.
        unsafe {
            let _ = CloseServiceHandle(self.0);
        }
    }
}

fn open_manager() -> Result<ScHandle> {
    // SAFETY: null machine and database names mean the local machine's default database.
    let handle = unsafe { OpenSCManagerW(PCWSTR::null(), PCWSTR::null(), SC_MANAGER_CONNECT) }
        .map_err(|e| audio_error("open service manager", e))?;
    Ok(ScHandle(handle))
}

fn open_service(manager: &ScHandle, name: &str, access: u32) -> Result<ScHandle> {
    let wide = super::wide::to_wide(name);
    // SAFETY: the manager handle is open; `wide` is a live NUL-terminated service name.
    let handle = unsafe { OpenServiceW(manager.0, PCWSTR(wide.as_ptr()), access) }
        .map_err(|e| audio_error("open service", format!("{name}: {e}")))?;
    Ok(ScHandle(handle))
}

fn state_of(service: &ScHandle, name: &str) -> Result<SERVICE_STATUS_CURRENT_STATE> {
    let mut status = SERVICE_STATUS_PROCESS::default();
    let size = u32::try_from(std::mem::size_of::<SERVICE_STATUS_PROCESS>()).unwrap_or(0);
    let mut needed = 0u32;
    // SAFETY: the byte view covers exactly the `status` structure, which lives for this call only.
    let buffer =
        unsafe { std::slice::from_raw_parts_mut((&raw mut status).cast::<u8>(), size as usize) };
    // SAFETY: `service` is open with query access; `buffer` is the structure's exact size.
    unsafe {
        QueryServiceStatusEx(
            service.0,
            SC_STATUS_PROCESS_INFO,
            Some(buffer),
            &raw mut needed,
        )
    }
    .map_err(|e| audio_error("query service", format!("{name}: {e}")))?;
    Ok(status.dwCurrentState)
}

fn wait_for_state(
    service: &ScHandle,
    name: &str,
    wanted: SERVICE_STATUS_CURRENT_STATE,
) -> Result<()> {
    let deadline = Instant::now() + SERVICE_WAIT;
    loop {
        if state_of(service, name)? == wanted {
            return Ok(());
        }
        if Instant::now() >= deadline {
            return Err(audio_error(
                "wait",
                format!("{name} did not reach the wanted state in 30 s"),
            ));
        }
        std::thread::sleep(POLL_INTERVAL);
    }
}
