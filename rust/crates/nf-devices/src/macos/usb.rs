// USB hardware-volume path for the Core Audio backend. The C transport in
// usb.c opens devices non-exclusively and sends only default-pipe requests.
// Descriptor parsing, family selection and the protocols live in
// crate::usb_volume; this file matches devices and keeps per-UID sessions.

use crate::types::{AudioDevice, DeviceError, DeviceVolume, Transport as AudioTransport};
use crate::usb_volume::{self as uv, ControlRequest, ControlSession, Transport};
use std::collections::HashMap;
use std::fmt::Write as _;
use std::sync::Mutex;
use std::time::Duration;

const DEVICE_CAPACITY: usize = 128;
const DESCRIPTOR_START: usize = 4096;

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct FfiUsbDevice {
    location_id: u32,
    vendor_id: u16,
    product_id: u16,
}

unsafe extern "C" {
    fn nf_usb_list(out: *mut FfiUsbDevice, capacity: usize, count: *mut usize) -> i32;
    fn nf_usb_config(location_id: u32, buffer: *mut u8, capacity: usize, length: *mut usize)
        -> i32;
    fn nf_usb_control(
        location_id: u32,
        bm_request_type: u8,
        b_request: u8,
        w_value: u16,
        w_index: u16,
        data: *mut u8,
        length: u16,
        actual: *mut u16,
    ) -> i32;
}

/// Default-pipe transport for one device (non-seize open per transfer).
struct Live {
    location_id: u32,
}

impl Transport for Live {
    fn control(&mut self, request: ControlRequest, data: &mut [u8]) -> Result<usize, DeviceError> {
        transfer(self.location_id, request, data)
    }

    fn sleep(&mut self, duration: Duration) {
        std::thread::sleep(duration);
    }
}

/// A matched device and its control session (Scarlett2 sequence state, the
/// last level written to a write-only device, write pacing).
struct Entry {
    location_id: u32,
    session: ControlSession,
}

/// Per-UID cache. `None` means the device was read and has no USB volume
/// control (including a failed probe), so it is not probed again. The lock
/// is held for a whole operation, which also serialises requests per device.
static CACHE: Mutex<Option<HashMap<String, Option<Entry>>>> = Mutex::new(None);

/// Runs `op` on the device's session. `Ok(None)` when the device has no USB
/// control. A failed operation drops the entry (the device may have moved
/// or been re-plugged), so the next call matches and initialises again;
/// a write-only device then restarts from its safe level 0.
fn with_session<T>(
    device: &AudioDevice,
    op: impl FnOnce(&mut ControlSession, &mut Live) -> Result<T, DeviceError>,
) -> Result<Option<T>, DeviceError> {
    let mut guard = CACHE
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    let map = guard.get_or_insert_with(HashMap::new);
    if !map.contains_key(&device.uid) {
        let entry = resolve(device)?;
        map.insert(device.uid.clone(), entry);
    }
    let Some(Some(entry)) = map.get_mut(&device.uid) else {
        return Ok(None);
    };
    let mut live = Live {
        location_id: entry.location_id,
    };
    let result = op(&mut entry.session, &mut live);
    if result.is_err() {
        map.remove(&device.uid);
    }
    result.map(Some)
}

/// Reads the current USB level for an output device. `Ok(None)` when the
/// device has no USB control. Write-only devices report the last level
/// written this session, or 0.0 (silent) before the first write.
pub fn volume(device: &AudioDevice) -> Result<Option<DeviceVolume>, DeviceError> {
    with_session(device, |session, live| {
        Ok(DeviceVolume {
            level: session.level(live)?,
            writable: session.writable(),
            path: "usb".to_string(),
        })
    })
}

/// Whether the level that [`volume`] read last is one the device holds. Sends
/// nothing.
pub fn knows_level(uid: &str) -> bool {
    CACHE
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
        .as_ref()
        .and_then(|sessions| sessions.get(uid)?.as_ref())
        .is_none_or(|entry| entry.session.knows_level())
}

/// Writes a level over USB. Returns the level now held, or `Ok(None)` when
/// the device has no USB control. Errors are returned as-is; no other
/// control is tried.
pub fn set_volume(device: &AudioDevice, level: f32) -> Result<Option<f32>, DeviceError> {
    with_session(device, |session, live| session.set_level(live, level))
}

fn resolve(device: &AudioDevice) -> Result<Option<Entry>, DeviceError> {
    let attached = attached()?;
    let Some(usb) = match_device(&device.uid, &attached) else {
        return Ok(None);
    };
    let descriptor = configuration(usb.location_id)?;
    let mut live = Live {
        location_id: usb.location_id,
    };
    Ok(
        uv::resolve(usb.vendor_id, usb.product_id, &descriptor, &mut live).map(|control| Entry {
            location_id: usb.location_id,
            session: ControlSession::new(control),
        }),
    )
}

/// CoreAudio USB UIDs carry the location ID as bare hex in the field before
/// the last one: `AppleUSBAudioEngine:Audient:Audient iD14:1124000:1,2` is
/// location 0x01124000. Matches only an attached device; anything else is no match.
fn match_device(uid: &str, attached: &[FfiUsbDevice]) -> Option<FfiUsbDevice> {
    let fields: Vec<&str> = uid.split(':').collect();
    if fields.len() < 4 {
        return None;
    }
    let field = fields[fields.len() - 2];
    let location = u32::from_str_radix(field, 16).ok()?;
    attached
        .iter()
        .copied()
        .find(|device| device.location_id == location)
}

fn attached() -> Result<Vec<FfiUsbDevice>, DeviceError> {
    let mut devices = vec![FfiUsbDevice::default(); DEVICE_CAPACITY];
    let mut count = 0_usize;
    // SAFETY: `devices` holds `DEVICE_CAPACITY` records and the shim writes at most that many.
    // `count` is always set; the truncate below clamps it to the capacity.
    let status = unsafe { nf_usb_list(devices.as_mut_ptr(), devices.len(), &mut count) };
    check(status, "list USB devices")?;
    devices.truncate(count.min(DEVICE_CAPACITY));
    Ok(devices)
}

fn configuration(location_id: u32) -> Result<Vec<u8>, DeviceError> {
    let mut buffer = vec![0_u8; DESCRIPTOR_START];
    for _ in 0..2 {
        let mut length = 0_usize;
        // SAFETY: the shim writes `wTotalLength` bytes only when `capacity` covers them. Otherwise
        // it returns NF_USB_BUFFER_TOO_SMALL with the needed length, so `buffer` is never written
        // past its length. `length` is a local.
        let status =
            unsafe { nf_usb_config(location_id, buffer.as_mut_ptr(), buffer.len(), &mut length) };
        if status == 5 && length > buffer.len() {
            buffer = vec![0_u8; length];
            continue;
        }
        check(status, "read the USB descriptor")?;
        buffer.truncate(length);
        return Ok(buffer);
    }
    Err(DeviceError::Io(
        "USB descriptor changed size while it was read".to_string(),
    ))
}

fn transfer(
    location_id: u32,
    request: ControlRequest,
    data: &mut [u8],
) -> Result<usize, DeviceError> {
    let mut actual = 0_u16;
    // SAFETY: `data` is valid for `length` bytes. `length` is `data.len()`, or u16::MAX when that
    // is larger, so it never exceeds the buffer. The shim moves at most `length` bytes and sets
    // `actual` to the count it reports.
    let status = unsafe {
        nf_usb_control(
            location_id,
            request.bm_request_type,
            request.b_request,
            request.w_value,
            request.w_index,
            data.as_mut_ptr(),
            u16::try_from(data.len()).unwrap_or(u16::MAX),
            &mut actual,
        )
    };
    check(status, "send a volume request")?;
    Ok(usize::from(actual))
}

fn check(status: i32, action: &str) -> Result<(), DeviceError> {
    let reason = match status {
        0 => return Ok(()),
        1 => "the device is no longer attached",
        2 => "macOS would not open the device, so another app may hold it",
        4 => "the device stalled the request",
        _ => "the transfer failed",
    };
    Err(DeviceError::Io(format!(
        "cannot {action} over USB: {reason}"
    )))
}

/// Diagnostic: matches each USB output, parses its descriptor and reads the
/// selected control. Never writes a level. (A Scarlett2 read runs the
/// protocol init, which sends INIT packets but changes no setting.)
pub fn probe_report() -> Result<String, DeviceError> {
    let mut out = String::new();
    let attached = attached()?;
    for usb in &attached {
        let _ = writeln!(
            out,
            "usb location=0x{:08x} vid=0x{:04x} pid=0x{:04x}",
            usb.location_id, usb.vendor_id, usb.product_id
        );
    }
    let devices = super::MacOsBackend::new().list_devices_inner()?;
    for device in devices
        .iter()
        .filter(|device| device.is_output() && device.transport == AudioTransport::Usb)
    {
        let _ = writeln!(out, "output uid={} name={}", device.uid, device.name);
        let matched = match_device(&device.uid, &attached);
        let _ = writeln!(
            out,
            "  matched location={:?}",
            matched.map(|d| format!("0x{:08x}", d.location_id))
        );
        let Some(usb) = matched else { continue };
        let topology = uv::parse_topology(&configuration(usb.location_id)?);
        let _ = writeln!(
            out,
            "  uac2={} audio_control_interface={} vendor_interface={:?} units={}",
            topology.is_uac2,
            topology.audio_control_interface,
            topology.vendor_interface,
            topology.units.len()
        );
        let report = with_session(device, |session, live| {
            let readback = session.control.readback();
            let level = session.level(live)?;
            Ok(format!(
                "  control {:?}\n  readable={} writable={} level={:.4}%",
                session.control,
                readback,
                session.writable(),
                level * 100.0
            ))
        });
        let _ = writeln!(
            out,
            "{}",
            match report {
                Ok(Some(text)) => text,
                Ok(None) => "  control: none".to_string(),
                Err(error) => format!("  control error: {error}"),
            }
        );
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn device(location_id: u32) -> FfiUsbDevice {
        FfiUsbDevice {
            location_id,
            vendor_id: 0x2708,
            product_id: 0x0008,
        }
    }

    #[test]
    fn uid_location_field_is_bare_hex_and_matches_only_attached_devices() {
        let attached = [device(0x0112_4000), device(0x0112_0000)];
        let uid = "AppleUSBAudioEngine:Audient:Audient iD14:1124000:1,2";
        assert_eq!(
            match_device(uid, &attached).map(|d| d.location_id),
            Some(0x0112_4000)
        );
        // Decimal reading of the same digits must not match anything.
        assert!(
            match_device("AppleUSBAudioEngine:X:Y:1124000:1,2", &[device(1_124_000)]).is_none()
        );
        assert!(match_device("AppleUSBAudioEngine:Audient:iD14:0112ffff:1,2", &attached).is_none());
        assert!(match_device("built-in:output", &attached).is_none());
        assert!(match_device("AppleUSBAudioEngine:x:y:zz:1", &attached).is_none());
    }
}
