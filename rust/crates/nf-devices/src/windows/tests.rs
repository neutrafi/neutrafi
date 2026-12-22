use crate::types::DeviceError;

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
fn an_unknown_output_is_not_reported_as_silent() {
    match output_playing("{0.0.0.00000000}.{00000000-0000-0000-0000-000000000000}") {
        Err(DeviceError::NotFound(_)) => {}
        Err(error) => eprintln!("skipping: {error}"),
        Ok(playing) => panic!("a made-up endpoint reported playing: {playing}"),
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
