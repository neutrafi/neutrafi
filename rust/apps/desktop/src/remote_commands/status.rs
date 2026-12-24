use super::{
    AppHandle, Arc, RemoteDeviceEntry, RemoteDevices, RemoteError, RemoteManager, RemotePairing,
    RemoteServer, RemoteStatus, RemoteSurveyStatus, ServerError,
};
use nf_remote_server::store::DeviceStore;
use std::path::Path;

pub(crate) fn status_for(
    server: Option<Arc<RemoteServer>>,
    manager: &RemoteManager,
    _app: &AppHandle,
) -> Result<RemoteStatus, RemoteError> {
    let error = manager.error();
    if let Some(server) = server {
        let info = server.info();
        let pairing = server
            .pairing_status()
            .map(|ticket| pairing_view(&server, ticket));
        let live = server.live_connections();
        Ok(RemoteStatus {
            enabled: true,
            running: true,
            desktop_name: info.desktop_name,
            pin: Some(info.pin),
            port: Some(info.local_addr.port()),
            host: Some(info.advertised_host),
            path: Some(info.path),
            mdns: info.advertised,
            pairing,
            pairing_question: server.pairing_question(),
            connected_phones: live.connections,
            connected_device_ids: live.device_ids,
            error,
        })
    } else {
        Ok(RemoteStatus {
            enabled: manager.listener.is_on(),
            running: false,
            desktop_name: computer_name(),
            pin: None,
            port: None,
            host: None,
            path: None,
            mdns: false,
            pairing: None,
            pairing_question: None,
            connected_phones: 0,
            connected_device_ids: Vec::new(),
            error,
        })
    }
}

pub(super) fn survey_status_for(
    manager: &RemoteManager,
    app: &AppHandle,
) -> Result<RemoteSurveyStatus, RemoteError> {
    let (pairing, remote) = match manager.current() {
        Some(server) => {
            let pairing = server
                .pairing_status()
                .map(|ticket| pairing_view(&server, ticket));
            (pairing, status_for(Some(server), manager, app)?)
        }
        None => (None, status_for(None, manager, app)?),
    };
    Ok(RemoteSurveyStatus {
        active: manager.surveys.is_active(),
        phone_connected: manager
            .current()
            .is_some_and(|server| server.joined_phones() > 0),
        survey: manager.surveys.snapshot(),
        pairing,
        remote,
    })
}

/// The paired phones. While Remote is off they are read from disk.
pub(super) fn paired_devices(
    server: Option<&RemoteServer>,
    data_dir: &Path,
) -> Result<RemoteDevices, RemoteError> {
    let (devices, live) = match server {
        Some(server) => (server.devices()?, server.live_connections()),
        None => (
            saved_devices(data_dir)?.list().map_err(ServerError::from)?,
            Default::default(),
        ),
    };
    let devices = devices
        .into_iter()
        .map(|device| {
            let connected = live.is_connected(&device.id);
            RemoteDeviceEntry { device, connected }
        })
        .collect();
    Ok(RemoteDevices { devices })
}

/// Forget a phone, also while Remote is off.
pub(super) fn forget_device(
    server: Option<&RemoteServer>,
    data_dir: &Path,
    id: &str,
) -> Result<(), RemoteError> {
    match server {
        Some(server) => server.revoke_device(id)?,
        None => saved_devices(data_dir)?
            .revoke(id)
            .map_err(ServerError::from)?,
    };
    Ok(())
}

fn saved_devices(data_dir: &Path) -> Result<DeviceStore, RemoteError> {
    Ok(DeviceStore::open(data_dir).map_err(ServerError::from)?)
}

pub(super) fn pairing_view(
    server: &RemoteServer,
    ticket: nf_remote_server::PairingTicket,
) -> RemotePairing {
    RemotePairing {
        uri: server.pairing_uri(&ticket),
        code: ticket.code,
        expires_at_ms: ticket.expires_at_ms,
        expires_in_sec: ticket.expires_in_sec,
    }
}

/// The computer's name as the phone and mDNS advertise it, within the
/// protocol's 128-character desktop name limit. Falls back to Neutrafi.
pub(crate) fn computer_name_from(raw: &str) -> String {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return "Neutrafi".to_string();
    }
    let mut end = trimmed.len().min(128);
    while end > 0 && !trimmed.is_char_boundary(end) {
        end -= 1;
    }
    let fitted = trimmed[..end].trim();
    if fitted.is_empty() {
        "Neutrafi".to_string()
    } else {
        fitted.to_string()
    }
}

pub(crate) fn computer_name() -> String {
    #[cfg(target_os = "macos")]
    if let Some(name) = mac_computer_name() {
        return computer_name_from(&name);
    }
    let raw = gethostname::gethostname().to_string_lossy().into_owned();
    computer_name_from(&raw)
}

/// The name from System Settings, such as "Anna's MacBook Air".
#[cfg(target_os = "macos")]
pub(super) fn mac_computer_name() -> Option<String> {
    use std::ffi::{c_char, CStr};
    extern "C" {
        fn nf_computer_name(out: *mut c_char, length: isize) -> bool;
    }
    let mut out = [0 as c_char; 512];
    // SAFETY: the shim writes at most `out.len()` bytes, NUL included.
    if !unsafe { nf_computer_name(out.as_mut_ptr(), out.len() as isize) } {
        return None;
    }
    // SAFETY: the shim returned true, so the array holds a NUL-ended string.
    let name = unsafe { CStr::from_ptr(out.as_ptr()) };
    Some(name.to_string_lossy().into_owned())
}
