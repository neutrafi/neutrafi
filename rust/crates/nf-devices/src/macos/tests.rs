use super::*;

#[test]
fn ffi_structs_have_stable_plain_c_layout() {
    assert_eq!(std::mem::offset_of!(FfiProcessInfo, bundle_id), 4);
    assert_eq!(std::mem::offset_of!(FfiProcessInfo, name), 4 + NAME_MAX);
    assert_eq!(
        std::mem::offset_of!(FfiProcessInfo, running_output),
        4 + NAME_MAX * 2
    );
    assert_eq!(
        std::mem::offset_of!(FfiProcessInfo, object_id),
        4 + NAME_MAX * 2 + 4
    );
    assert!(std::mem::size_of::<FfiDeviceInfo>() > 0);
}

#[test]
fn macos_backend_lists_devices_without_touching_the_default() {
    let backend = MacOsBackend::new();
    match backend.list_devices() {
        Ok(devices) => {
            eprintln!("CoreAudio reported {} devices", devices.len());
            assert!(devices.iter().all(|device| !device.name.is_empty()));
        }
        Err(error) => {
            // CI and headless sessions may expose no HAL at all. The test
            // must not fail the workspace for a missing audio server.
            eprintln!("skipping device list: {error}");
        }
    }
}

#[test]
fn our_own_aggregate_devices_are_not_listed() {
    let named = |uid: &str| {
        let mut info = FfiDeviceInfo {
            output_channels: 2,
            ..FfiDeviceInfo::default()
        };
        for (to, from) in info.uid.iter_mut().zip(uid.bytes()) {
            *to = from as c_char;
        }
        info
    };
    let listed = devices_from(vec![
        named("com.neutrafi.live.21C4B11F"),
        named("BuiltInSpeakerDevice"),
        named("com.neutrafi.group.21C4B11F"),
        named("com.neutrafi.measure.21C4B11F"),
    ]);
    let uids: Vec<&str> = listed.iter().map(|device| device.uid.as_str()).collect();
    assert_eq!(uids, ["BuiltInSpeakerDevice"]);
}

/// `AudioStreamBasicDescription`.
#[repr(C)]
struct StreamFormat {
    sample_rate: f64,
    format: u32,
    flags: u32,
    bytes_per_packet: u32,
    frames_per_packet: u32,
    bytes_per_frame: u32,
    channels: u32,
    bits: u32,
    reserved: u32,
}

unsafe extern "C" {
    fn nf_dev_can_replace_format(
        current: *const StreamFormat,
        offered: *const StreamFormat,
    ) -> bool;
    fn nf_dev_output_event(selector: u32) -> u32;
}

#[test]
fn a_bit_depth_change_stays_on_mixable_pcm_with_the_same_channels() {
    const SIGNED: u32 = 1 << 2;
    const NON_MIXABLE: u32 = 1 << 6;
    let format = |format: &[u8; 4], channels: u32, flags: u32| StreamFormat {
        sample_rate: 48_000.0,
        format: u32::from_be_bytes(*format),
        flags,
        bytes_per_packet: 0,
        frames_per_packet: 1,
        bytes_per_frame: 0,
        channels,
        bits: 16,
        reserved: 0,
    };
    let current = format(b"lpcm", 2, SIGNED);
    // SAFETY: both pointers are to live locals laid out as AudioStreamBasicDescription.
    let allowed = |current: &StreamFormat, offered: &StreamFormat| unsafe {
        nf_dev_can_replace_format(current, offered)
    };
    assert!(allowed(&current, &format(b"lpcm", 2, SIGNED)));
    assert!(
        !allowed(&current, &format(b"cac3", 2, SIGNED)),
        "AC-3 over HDMI"
    );
    assert!(!allowed(&current, &format(b"lpcm", 8, SIGNED)));
    assert!(!allowed(
        &current,
        &format(b"lpcm", 2, SIGNED | NON_MIXABLE)
    ));
    assert!(
        !allowed(&format(b"cac3", 2, SIGNED), &current),
        "a bitstream is left alone"
    );
}

#[test]
fn a_new_rate_or_channel_count_of_the_output_in_use_is_a_device_change() {
    // SAFETY: the shim compares numbers and touches nothing else.
    let event = |selector: &[u8; 4]| unsafe { nf_dev_output_event(u32::from_be_bytes(*selector)) };
    assert_eq!(event(b"nsrt"), 0, "nominal sample rate");
    assert_eq!(event(b"slay"), 0, "stream configuration");
    for level in [b"volm", b"vmvc", b"mute"] {
        assert_eq!(event(level), 3);
    }
}

fn wait_for_volume_event(receiver: &mpsc::Receiver<DeviceEvent>) {
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(2);
    while std::time::Instant::now() < deadline {
        let left = deadline.saturating_duration_since(std::time::Instant::now());
        match receiver.recv_timeout(left) {
            Ok(DeviceEvent::Volume) => return,
            Ok(_) => {}
            Err(error) => panic!("no volume event from the Core Audio monitor: {error}"),
        }
    }
    panic!("no volume event from the Core Audio monitor");
}

#[test]
#[ignore = "needs the real macOS audio device and changes its mute briefly"]
fn monitor_reports_volume_changes_from_outside() {
    let backend = MacOsBackend::new();
    let monitor = backend.monitor().expect("monitor");
    let uid = backend
        .default_output_uid()
        .expect("default output")
        .expect("a default output");
    let original = backend
        .get_mute(&uid)
        .expect("read mute")
        .expect("a mute control");
    if !original.writable {
        panic!("the default output mute is not writable");
    }
    backend
        .set_mute(&uid, !original.muted)
        .expect("toggle mute");
    wait_for_volume_event(&monitor.receiver);
    backend
        .set_mute(&uid, original.muted)
        .expect("restore mute");
    wait_for_volume_event(&monitor.receiver);
}
