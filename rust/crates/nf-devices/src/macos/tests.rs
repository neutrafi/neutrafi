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
