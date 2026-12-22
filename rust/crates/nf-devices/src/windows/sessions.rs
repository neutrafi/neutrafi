//! App audio sessions on the render endpoints: who plays, and each app's own
//! level and mute in the Windows mixer.

use super::names::{file_description, file_name, process_exe, session_display_name, without_exe};
use super::{os, render_device, with_enumerator, WindowsBackend, APP_MAX_LEVEL};
use crate::service::AppMixer;
use crate::types::DeviceError;
use std::collections::BTreeMap;
use windows::core::Interface;
use windows::Win32::Foundation::S_OK;
use windows::Win32::Media::Audio::Endpoints::IAudioMeterInformation;
use windows::Win32::Media::Audio::{
    eRender, AudioSessionStateActive, AudioSessionStateExpired, IAudioSessionControl2,
    IAudioSessionManager2, IMMDevice, IMMDeviceEnumerator, ISimpleAudioVolume, DEVICE_STATE_ACTIVE,
};
use windows::Win32::System::Com::CLSCTX_ALL;

pub(super) struct SessionInfo {
    pub(super) identifier: String,
    pub(super) name: String,
    pub(super) pid: u32,
    pub(super) active: bool,
    pub(super) level: u32,
    pub(super) muted: bool,
    pub(super) peak: f32,
}

/// Visits every live session on every active render endpoint.
pub(super) fn for_each_session(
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
        visit_sessions(&device, &mut visit)?;
    }
    Ok(())
}

/// Visits every live session on one render endpoint.
fn visit_sessions(
    device: &IMMDevice,
    visit: &mut impl FnMut(&SessionInfo, &ISimpleAudioVolume) -> Result<(), DeviceError>,
) -> Result<(), DeviceError> {
    // SAFETY: `device` is a live IMMDevice. Activate with CLSCTX_ALL and no activation
    // parameters writes an owned IAudioSessionManager2. It is released when this
    // function returns.
    let Ok(manager) = (unsafe { device.Activate::<IAudioSessionManager2>(CLSCTX_ALL, None) })
    else {
        return Ok(());
    };
    // SAFETY: `manager` is live. GetSessionEnumerator writes an owned enumerator through an
    // out-pointer.
    let Ok(sessions) = (unsafe { manager.GetSessionEnumerator() }) else {
        return Ok(());
    };
    // SAFETY: `sessions` is live. GetCount writes one count through an out-pointer.
    let Ok(count) = (unsafe { sessions.GetCount() }) else {
        return Ok(());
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
    Ok(())
}

/// Whether an app plays on the render endpoint `uid` now. Sound on another
/// output does not count.
pub fn output_playing(uid: &str) -> Result<bool, DeviceError> {
    with_enumerator(|enumerator| {
        let mut playing = false;
        visit_sessions(&render_device(enumerator, uid)?, &mut |session, _| {
            playing |= session.active;
            Ok(())
        })?;
        Ok(playing)
    })
}

impl WindowsBackend {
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
