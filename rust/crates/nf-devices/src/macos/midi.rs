// CoreMIDI path for MIDI-controlled hardware volume. The C transport in
// midi.c only enumerates, sends and listens; protocol encoding, the device
// table and endpoint matching live in crate::midi_volume. Nothing is sent to
// a MIDI device unless its USB vendor/product ID is in that table.

use crate::midi_volume::{self as mv, MidiDevice, MidiEndpoint, Protocol};
use crate::types::{AudioDevice, DeviceError, DeviceVolume};
use std::collections::HashMap;
use std::ffi::{c_char, CStr};
use std::sync::{LazyLock, Mutex};

const NAME_MAX: usize = 128;
const OBJECT_NOT_FOUND: i32 = -10842; // kMIDIObjectNotFound

#[repr(C)]
#[derive(Clone, Copy)]
struct FfiMidiEndpoint {
    unique_id: i32,
    device: u32,
    entity: u32,
    index: u32,
    location: u32,
    vendor_product: u32,
    is_source: u8,
    has_location: u8,
    has_vendor_product: u8,
    name: [c_char; NAME_MAX],
}

impl Default for FfiMidiEndpoint {
    fn default() -> Self {
        Self {
            unique_id: 0,
            device: 0,
            entity: 0,
            index: 0,
            location: 0,
            vendor_product: 0,
            is_source: 0,
            has_location: 0,
            has_vendor_product: 0,
            name: [0; NAME_MAX],
        }
    }
}

type Callback = extern "C" fn(i32, *const u8, usize);

unsafe extern "C" {
    fn nf_midi_list(out: *mut FfiMidiEndpoint, capacity: usize, count: *mut usize) -> i32;
    fn nf_midi_send(unique_id: i32, bytes: *const u8, length: usize) -> i32;
    fn nf_midi_listen(unique_id: i32, callback: Callback) -> i32;
    fn nf_midi_usb_ids(location: u32, vendor: *mut u16, product: *mut u16) -> i32;
}

/// Last known level per audio UID: what was last written, or what a UCX II
/// reported. Absent means unknown and reads as 0.0, never unity, so the
/// first relative change can only produce a quiet level.
static LEVELS: LazyLock<Mutex<HashMap<String, f32>>> = LazyLock::new(Default::default);

/// Connected UCX II sources: source unique ID -> (audio UID, reassembler).
static LISTENERS: LazyLock<Mutex<HashMap<i32, (String, mv::SysexAssembler)>>> =
    LazyLock::new(Default::default);

struct Route {
    model: &'static MidiDevice,
    destination: i32,
    source: Option<i32>,
}

/// Level of a table device. `Ok(None)` for any device not in the table.
/// For a UCX II, the first call connects its source and asks for a register
/// dump; the read-back level arrives asynchronously.
pub fn volume(device: &AudioDevice) -> Result<Option<DeviceVolume>, DeviceError> {
    let Some(route) = route(device)? else {
        return Ok(None);
    };
    if route.model.protocol == Protocol::RmeUcxII {
        listen(&device.uid, &route)?;
    }
    Ok(Some(reported(level(&device.uid))))
}

/// Like [`volume`] but sends nothing: the last known level only. For device
/// listings, which must stay free of MIDI traffic.
pub fn known_volume(device: &AudioDevice) -> Result<Option<DeviceVolume>, DeviceError> {
    Ok(route(device)?.map(|_| reported(level(&device.uid))))
}

/// Writes a level to a table device. `Ok(None)` for any device not in the
/// table. MIDI has no acknowledgement, so the returned level is the one sent.
pub fn set_volume(device: &AudioDevice, level: f32) -> Result<Option<DeviceVolume>, DeviceError> {
    let Some(route) = route(device)? else {
        return Ok(None);
    };
    let messages = mv::messages(route.model.protocol, level)
        .ok_or_else(|| DeviceError::Invalid("volume level must be a finite number".to_string()))?;
    for message in &messages {
        send(&route, message)?;
    }
    // shortcut: a UCX II dump already in flight may overwrite this with the
    // pre-write value until the device's next update; fine for a poll-driven UI.
    let level = level.clamp(0.0, 1.0);
    store(&device.uid, level);
    Ok(Some(reported(level)))
}

fn reported(level: f32) -> DeviceVolume {
    DeviceVolume {
        level,
        writable: true,
        path: "midi".to_string(),
    }
}

fn level(uid: &str) -> f32 {
    LEVELS
        .lock()
        .ok()
        .and_then(|levels| levels.get(uid).copied())
        .unwrap_or(0.0)
}

/// Whether a level was written to this device, or reported by it.
pub fn knows_level(uid: &str) -> bool {
    LEVELS.lock().is_ok_and(|levels| levels.contains_key(uid))
}

fn store(uid: &str, level: f32) {
    if let Ok(mut levels) = LEVELS.lock() {
        levels.insert(uid.to_string(), level);
    }
}

/// Matches the audio device to its table entry and MIDI ports. No MIDI
/// traffic. A table device without a matching port is an error, not a
/// silent fallback.
fn route(device: &AudioDevice) -> Result<Option<Route>, DeviceError> {
    let Some(location) = mv::uid_location(&device.uid) else {
        return Ok(None);
    };
    let Some(model) = usb_ids(location).and_then(|(vendor, product)| mv::lookup(vendor, product))
    else {
        return Ok(None);
    };
    let endpoints = endpoints()?;
    let (destination, source) =
        mv::select_endpoints(location, model, &endpoints).ok_or_else(|| {
            DeviceError::Unsupported(format!(
                "{} exposes no matching CoreMIDI port; {}",
                model.name, model.hint
            ))
        })?;
    Ok(Some(Route {
        model,
        destination: destination.unique_id,
        source: source.map(|source| source.unique_id),
    }))
}

fn listen(uid: &str, route: &Route) -> Result<(), DeviceError> {
    let Some(source) = route.source else {
        return Ok(()); // no input port: write-only
    };
    {
        let mut listeners = LISTENERS
            .lock()
            .map_err(|_| DeviceError::Io("MIDI listener state is poisoned".to_string()))?;
        if listeners.contains_key(&source) {
            return Ok(());
        }
        listeners.insert(source, (uid.to_string(), mv::SysexAssembler::default()));
    }
    // SAFETY: `on_midi` is a plain extern "C" fn with a 'static lifetime, so the shim can
    // keep the pointer. Its LISTENERS entry was inserted above, so the first callback finds it.
    let status = unsafe { nf_midi_listen(source, on_midi) };
    if status != 0 {
        forget(source);
        return Err(error(route.model, "listen to", status));
    }
    let (reg, val) = mv::UCX2_REFRESH;
    send(route, &mv::ucx2_sysex(reg, val))
}

fn forget(source: i32) {
    if let Ok(mut listeners) = LISTENERS.lock() {
        listeners.remove(&source);
    }
}

/// Runs on a CoreMIDI thread. Keeps the latest line-out-1 register value.
extern "C" fn on_midi(source: i32, bytes: *const u8, length: usize) {
    if bytes.is_null() {
        return;
    }
    // SAFETY: CoreMIDI's read proc passes `bytes` as one packet's data with `length` readable
    // bytes. The slice is used only inside this call. `bytes` was checked for null above.
    let bytes = unsafe { std::slice::from_raw_parts(bytes, length) };
    let Ok(mut listeners) = LISTENERS.lock() else {
        return;
    };
    let Some((uid, assembler)) = listeners.get_mut(&source) else {
        return;
    };
    let mut latest = None;
    assembler.push(bytes, |frame| {
        for (reg, value) in mv::ucx2_registers(frame) {
            if reg == mv::UCX2_LINE_OUT_1 {
                latest = Some(mv::ucx2_level(value));
            }
        }
    });
    if let Some(level) = latest {
        store(uid, level);
    }
}

fn send(route: &Route, message: &[u8]) -> Result<(), DeviceError> {
    // SAFETY: `message` is a live slice for the call. The shim copies the bytes into its own
    // packet list and rejects an empty message or one over 256 bytes, so the copy stays inside
    // its 512-byte buffer.
    let status = unsafe { nf_midi_send(route.destination, message.as_ptr(), message.len()) };
    if status == 0 {
        return Ok(());
    }
    // The port may have been re-created; reconnect on the next read.
    if let Some(source) = route.source {
        forget(source);
    }
    Err(error(route.model, "send to", status))
}

fn error(model: &MidiDevice, action: &str, status: i32) -> DeviceError {
    let reason = if status == OBJECT_NOT_FOUND {
        "the MIDI port is gone".to_string()
    } else {
        format!("CoreMIDI error {status}")
    };
    DeviceError::Io(format!(
        "cannot {action} {} over MIDI: {reason}; {}",
        model.name, model.hint
    ))
}

fn usb_ids(location: u32) -> Option<(u16, u16)> {
    let (mut vendor, mut product) = (0_u16, 0_u16);
    // SAFETY: `vendor` and `product` are locals. The shim writes them only when it returns 0.
    (unsafe { nf_midi_usb_ids(location, &mut vendor, &mut product) } == 0)
        .then_some((vendor, product))
}

fn endpoints() -> Result<Vec<MidiEndpoint>, DeviceError> {
    let mut capacity = 64_usize;
    loop {
        let mut items = vec![FfiMidiEndpoint::default(); capacity];
        let mut count = 0_usize;
        // SAFETY: `items` holds `capacity` records. The shim fills at most `capacity` of them and
        // sets `count` to the total; a count above `capacity` makes the loop retry.
        let status = unsafe { nf_midi_list(items.as_mut_ptr(), items.len(), &mut count) };
        if status != 0 {
            return Err(DeviceError::Io(format!(
                "cannot list CoreMIDI devices: error {status}"
            )));
        }
        if count > capacity {
            capacity = count + 8;
            continue;
        }
        items.truncate(count);
        return Ok(items
            .iter()
            .map(|item| MidiEndpoint {
                device: item.device,
                location: (item.has_location != 0).then_some(item.location),
                vendor_product: (item.has_vendor_product != 0).then_some(item.vendor_product),
                entity: item.entity,
                index: item.index,
                is_source: item.is_source != 0,
                // SAFETY: the shim zeroes each record, then writes the name with CFStringGetCString
                // into the whole array, so it ends in a NUL. Only records below `count` are read.
                name: unsafe { CStr::from_ptr(item.name.as_ptr()) }
                    .to_string_lossy()
                    .into_owned(),
                unique_id: item.unique_id,
            })
            .collect());
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::service::DeviceBackend;
    use crate::types::Transport;

    #[test]
    fn write_only_level_starts_silent_and_tracks_writes() {
        let uid = "test:midi:never-written";
        assert_eq!(level(uid), 0.0);
        assert_eq!(reported(level(uid)).path, "midi");
        assert!(!knows_level(uid));
        store(uid, 0.25);
        assert_eq!(level(uid), 0.25);
        assert!(knows_level(uid));
    }

    #[test]
    fn ffi_endpoint_layout_matches_c() {
        assert_eq!(std::mem::offset_of!(FfiMidiEndpoint, is_source), 24);
        assert_eq!(std::mem::offset_of!(FfiMidiEndpoint, name), 27);
        assert_eq!(std::mem::size_of::<FfiMidiEndpoint>(), 28 + NAME_MAX);
    }

    /// Read-only: enumerates CoreMIDI and matches attached USB outputs.
    /// Never sends; `route` performs no MIDI traffic.
    #[test]
    fn enumeration_and_matching_are_read_only() {
        match endpoints() {
            Ok(list) => {
                for endpoint in &list {
                    eprintln!("midi endpoint {endpoint:?}");
                }
            }
            Err(error) => eprintln!("CoreMIDI unavailable: {error}"),
        }
        let Ok(devices) = super::super::MacOsBackend::new().list_devices() else {
            return;
        };
        for device in devices
            .iter()
            .filter(|device| device.is_output() && device.transport == Transport::Usb)
        {
            let location = mv::uid_location(&device.uid);
            let ids = location.and_then(usb_ids);
            eprintln!(
                "usb output {} location={location:x?} ids={ids:x?}",
                device.uid
            );
            if ids.and_then(|(v, p)| mv::lookup(v, p)).is_none() {
                assert!(matches!(route(device), Ok(None)));
            }
        }
    }
}
