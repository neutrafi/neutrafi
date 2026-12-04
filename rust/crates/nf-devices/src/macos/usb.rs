// USB class-control path for the Core Audio backend. The C transport in
// usb.c opens devices non-exclusively and sends only default-pipe requests.
// Descriptor parsing and node selection live in crate::usb_volume.

use crate::types::{AudioDevice, DeviceError, DeviceVolume, Transport};
use crate::usb_volume::{self as uv, ControlRequest, VolumeControl};
use std::collections::HashMap;
use std::fmt::Write as _;
use std::sync::Mutex;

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

/// A matched and parsed device. `None` in the cache means the device was
/// read and has no USB volume control, so it is not probed again.
#[derive(Clone, Copy, Debug)]
struct Resolved {
    location_id: u32,
    control: VolumeControl,
}

static CACHE: Mutex<Option<HashMap<String, Option<Resolved>>>> = Mutex::new(None);

/// Reads the current USB level for an output device. `Ok(None)` when the
/// device has no USB control. Never writes.
pub fn volume(device: &AudioDevice) -> Result<Option<DeviceVolume>, DeviceError> {
    let Some(found) = resolve(device)? else {
        return Ok(None);
    };
    let level = read_level(&device.uid, &found)?;
    Ok(Some(DeviceVolume {
        level,
        writable: true,
        path: "usb".to_string(),
    }))
}

/// Writes a level over USB after confirming the node answers. Returns the
/// read-back level, or `Ok(None)` when the device has no USB control.
pub fn set_volume(device: &AudioDevice, level: f32) -> Result<Option<f32>, DeviceError> {
    let Some(found) = resolve(device)? else {
        return Ok(None);
    };
    let scale = found.control.scale;
    let raw = uv::encode(scale, level)
        .ok_or_else(|| DeviceError::Invalid("volume level must be a finite number".to_string()))?;
    // Reads before writes: the node must answer GET_CUR before any SET_CUR.
    read_level(&device.uid, &found)?;
    let mut data = raw.to_le_bytes();
    let request = uv::current_request(&found.control, true);
    guarded(&device.uid, transfer(found.location_id, request, &mut data))?;
    let observed = read_level(&device.uid, &found)?;
    let expected = uv::decode(scale, raw);
    if (observed - expected).abs() > 0.02_f32.max(expected * 0.02) {
        return Err(DeviceError::Io(format!(
            "USB device kept {:.1}% after a write to {:.1}%",
            observed * 100.0,
            expected * 100.0
        )));
    }
    Ok(Some(observed))
}

fn read_level(uid: &str, found: &Resolved) -> Result<f32, DeviceError> {
    let mut data = [0_u8; 2];
    let request = uv::current_request(&found.control, false);
    let length = guarded(uid, transfer(found.location_id, request, &mut data))?;
    if length < data.len() {
        return Err(DeviceError::Io(
            "USB device returned a short volume reply".to_string(),
        ));
    }
    Ok(uv::decode(found.control.scale, i16::from_le_bytes(data)))
}

/// A failed transfer may mean the device moved or was re-plugged, so the
/// cached location is dropped and the next call matches again.
fn guarded<T>(uid: &str, result: Result<T, DeviceError>) -> Result<T, DeviceError> {
    if result.is_err() {
        if let Ok(mut cache) = CACHE.lock() {
            if let Some(map) = cache.as_mut() {
                map.remove(uid);
            }
        }
    }
    result
}

fn resolve(device: &AudioDevice) -> Result<Option<Resolved>, DeviceError> {
    if let Ok(cache) = CACHE.lock() {
        if let Some(entry) = cache.as_ref().and_then(|map| map.get(&device.uid)) {
            return Ok(*entry);
        }
    }
    let attached = attached()?;
    let Some(usb) = match_device(&device.uid, &attached) else {
        return Ok(None);
    };
    let descriptor = configuration(usb.location_id)?;
    let topology = uv::parse_topology(&descriptor);
    let interface = topology.audio_control_interface;
    let control = uv::select_control(
        Some(usb.vendor_id),
        Some(usb.product_id),
        &topology,
        |entity| {
            let request = uv::range_request(entity, uv::FU_VOLUME_SELECTOR, interface);
            let mut data = [0_u8; 64];
            let length = transfer(usb.location_id, request, &mut data).ok()?;
            uv::parse_range(&data[..length])
        },
    );
    let resolved = control.map(|control| Resolved {
        location_id: usb.location_id,
        control,
    });
    if let Ok(mut cache) = CACHE.lock() {
        cache
            .get_or_insert_with(HashMap::new)
            .insert(device.uid.clone(), resolved);
    }
    Ok(resolved)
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
    let status = unsafe { nf_usb_list(devices.as_mut_ptr(), devices.len(), &mut count) };
    check(status, "list USB devices")?;
    devices.truncate(count.min(DEVICE_CAPACITY));
    Ok(devices)
}

fn configuration(location_id: u32) -> Result<Vec<u8>, DeviceError> {
    let mut buffer = vec![0_u8; DESCRIPTOR_START];
    for _ in 0..2 {
        let mut length = 0_usize;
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

/// Read-only diagnostic: matches each USB output, parses its descriptor and
/// reads the selected control with GET_CUR. Never sends SET_CUR.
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
        .filter(|device| device.is_output() && device.transport == Transport::Usb)
    {
        let _ = writeln!(out, "output uid={} name={}", device.uid, device.name);
        let matched = match_device(&device.uid, &attached);
        let _ = writeln!(
            out,
            "  matched location={:?}",
            matched.map(|d| format!("0x{:08x}", d.location_id))
        );
        let Some(usb) = matched else { continue };
        let descriptor = configuration(usb.location_id)?;
        let topology = uv::parse_topology(&descriptor);
        let _ = writeln!(
            out,
            "  uac2={} audio_control_interface={} units={}",
            topology.is_uac2,
            topology.audio_control_interface,
            topology.units.len()
        );
        match resolve(device)? {
            None => {
                let _ = writeln!(out, "  control: none");
            }
            Some(found) => {
                let raw = {
                    let mut data = [0_u8; 2];
                    let request = uv::current_request(&found.control, false);
                    transfer(found.location_id, request, &mut data)?;
                    i16::from_le_bytes(data)
                };
                let _ = writeln!(
                    out,
                    "  control entity=0x{:02x} selector=0x{:02x} channel={} interface={} scale={:?}",
                    found.control.entity,
                    found.control.selector,
                    found.control.channel,
                    found.control.interface,
                    found.control.scale
                );
                let _ = writeln!(
                    out,
                    "  GET_CUR raw={} ({:.4}% level)",
                    raw,
                    uv::decode(found.control.scale, raw) * 100.0
                );
            }
        }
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
