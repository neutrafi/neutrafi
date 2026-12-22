use super::*;

mod devices;
mod errors;
mod network;
mod state;
use crate::correction_commands::CorrectionControl;
use nf_correction::{CorrectionSettings, CorrectionSource};
use nf_devices::{sample_output, DeviceVolume, FakeBackend};
use nf_eq::{Channel, FilterKind, ParametricBand};
use nf_profile::Correction;
use std::fs;
use std::time::{SystemTime, UNIX_EPOCH};

pub(crate) fn temp_store() -> (PathBuf, ProfileStore) {
    // The clock alone is not enough: macOS counts microseconds, so two tests
    // could share a folder and one would delete it under the other.
    static NEXT: AtomicU64 = AtomicU64::new(0);
    let next = NEXT.fetch_add(1, Ordering::SeqCst);
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let root = std::env::temp_dir().join(format!(
        "nf-desktop-remote-{}-{now}-{next}",
        std::process::id()
    ));
    fs::create_dir_all(&root).unwrap();
    let store = ProfileStore::new(root.join("profiles"));
    store.ensure_seeded().unwrap();
    (root, store)
}

pub(super) type RecordedEvents = Arc<Mutex<Vec<CorrectionSnapshot>>>;
pub(super) type RecordedVolume = Arc<Mutex<Vec<VolumeChange>>>;

/// A default output with writable volume (50 %) and mute, like a USB DAC.
pub(super) fn usb_output() -> FakeBackend {
    let mut device = sample_output("dac", "Desk DAC");
    device.is_default_output = true;
    device.volume = Some(DeviceVolume {
        level: 0.5,
        writable: true,
        path: "usb".to_string(),
    });
    FakeBackend::with_devices(vec![device])
}

pub(super) fn backend_with_correction(
    root: &std::path::Path,
    store: ProfileStore,
) -> (
    DesktopRemoteBackend,
    Arc<Mutex<CorrectionControl>>,
    RecordedEvents,
) {
    let (backend, control, events, _) = backend_with_devices(root, store, usb_output());
    (backend, control, events)
}

pub(super) fn backend_with_devices(
    root: &std::path::Path,
    store: ProfileStore,
    devices: FakeBackend,
) -> (
    DesktopRemoteBackend,
    Arc<Mutex<CorrectionControl>>,
    RecordedEvents,
    RecordedVolume,
) {
    let control = Arc::new(Mutex::new(CorrectionControl::default()));
    control
        .lock()
        .unwrap()
        .set_settings(CorrectionSettings {
            enabled: true,
            source: CorrectionSource::Headphone,
            bands: vec![ParametricBand {
                enabled: true,
                kind: FilterKind::Peaking,
                frequency_hz: 1_000.0,
                gain_db: 3.0,
                q: 1.0,
                channel: Channel::Both,
            }],
            preamp_db: 0.0,
        })
        .expect("correction settings");
    let events: RecordedEvents = Arc::new(Mutex::new(Vec::new()));
    let sink = {
        let events = Arc::clone(&events);
        Arc::new(move |snapshot: &CorrectionSnapshot| {
            events.lock().unwrap().push(snapshot.clone());
        }) as CorrectionEventSink
    };
    let volume: RecordedVolume = Arc::new(Mutex::new(Vec::new()));
    let volume_sink = {
        let volume = Arc::clone(&volume);
        Arc::new(move |change: &VolumeChange| {
            volume.lock().unwrap().push(change.clone());
        }) as VolumeEventSink
    };
    (
        DesktopRemoteBackend::new(
            None,
            store,
            SurveyHub::new(root.join("app-data")),
            Arc::clone(&control),
            Some(sink),
            // The backend lives for the server's lifetime; tests leak one fake.
            Box::leak(Box::new(devices)),
            Some(volume_sink),
        ),
        control,
        events,
        volume,
    )
}

#[test]
pub(super) fn phone_volume_and_mute_drive_a_writable_output_device() {
    let (root, store) = temp_store();
    let devices = usb_output();
    let (backend, control, _, volume) = backend_with_devices(&root, store, devices.clone());

    let initial = backend.state();
    assert_eq!(initial.volume, 50.0);
    assert!(!initial.mute);
    let output = initial.output.expect("the default output is reported");
    assert_eq!(output.device_id, "dac");
    assert_eq!(output.name, "Desk DAC");
    assert_eq!(output.sample_rate_hz, 48_000);
    assert_eq!(output.channels, 2);

    backend.set_volume(72.5).unwrap();
    assert_eq!(devices.get_volume("dac").unwrap().unwrap().level, 0.725);
    assert_eq!(
        control.lock().unwrap().software_volume(),
        1.0,
        "the software volume stays at unity when the device has its own"
    );
    backend.set_mute(true).unwrap();
    assert!(devices.get_mute("dac").unwrap().unwrap().muted);
    assert!(!control.lock().unwrap().software_muted());

    let state = backend.state();
    assert_eq!(state.volume, 72.5);
    assert!(state.mute, "set_volume and set_mute are independent");
    let recorded = volume.lock().unwrap().clone();
    assert_eq!(recorded.len(), 2);
    assert_eq!(recorded[1].path, "usb");
    assert!(recorded[1].muted);

    // A volume key on the Mac is reported without a phone command.
    volume_control::step(&devices, &control, volume_control::STEP, false).unwrap();
    let state = backend.state();
    assert_eq!(state.volume, 74.0);
    assert!(!state.mute, "a key step unmutes, like macOS");
    let _ = fs::remove_dir_all(root);
}

#[test]
pub(super) fn only_a_changed_remote_preference_acts() {
    let last = Mutex::new(None);
    assert!(preference_changed(&last, false), "first value acts");
    assert!(
        !preference_changed(&last, false),
        "a reload of other keys does not stop Remote"
    );
    assert!(preference_changed(&last, true));
    assert!(!preference_changed(&last, true));
    assert!(preference_changed(&last, false));
}

#[tokio::test]
pub(super) async fn remote_preference_on_starts_a_listener_at_launch() {
    let (root, store) = temp_store();
    let path = root.join("config.toml");
    fs::write(&path, "[remote]\nenabled = true\n").unwrap();
    let manager = crate::config::ConfigManager::open(path.clone());
    assert!(manager.config().remote.enabled);
    let mut config = server_config_for_launch(
        manager.config().remote.enabled,
        root.join("remote"),
        "Study Mac".to_string(),
        "0.1.0".to_string(),
    )
    .expect("enabled preference asks for a listener");
    config.port = 0;
    config.bind = nf_remote_server::BindMode::Loopback;
    config.bind_addr = Some("127.0.0.1".parse().unwrap());
    config.advertise = false;
    let (backend, _, _) = backend_with_correction(&root, store);
    let server = RemoteServer::start(config, Arc::new(backend))
        .await
        .expect("listener starts");
    assert_eq!(server.info().desktop_name, "Study Mac");
    assert!(server.local_addr().port() > 0);
    assert!(server_config_for_launch(
        false,
        root.join("remote"),
        "Study Mac".to_string(),
        "0.1.0".to_string(),
    )
    .is_none());
    server.shutdown();
    let _ = fs::remove_dir_all(root);
}

#[test]
pub(super) fn computer_name_fits_the_protocol_limit_and_falls_back() {
    assert_eq!(computer_name_from("  Study-Mac  "), "Study-Mac");
    assert_eq!(computer_name_from("   "), "Neutrafi");
    let long = format!("{}-{}", "a".repeat(120), "b".repeat(30));
    let fitted = computer_name_from(&long);
    assert!(fitted.len() <= 128);
    assert_eq!(fitted, format!("{}-{}", "a".repeat(120), "bbbbbbb"));
    assert!(!computer_name().is_empty());
    assert!(computer_name().len() <= 128);
}

#[test]
pub(super) fn state_lists_switchable_outputs_in_device_order() {
    let (root, store) = temp_store();
    let mut main = sample_output("main", "Main Output");
    main.is_default_output = true;
    let mut phones = sample_output("phones", "Headphones");
    phones.nominal_sample_rate = 44_100.0;
    let mut input = sample_output("input", "USB Mic");
    input.kind = nf_devices::DeviceKind::Input;
    input.output_channels = 0;
    input.input_channels = 2;
    let mut mono = sample_output("mono", "Mono Out");
    mono.output_channels = 1;
    let mut gone = sample_output("gone", "Gone");
    gone.alive = false;
    let mut long_id = sample_output("long", "Long");
    long_id.uid = "x".repeat(257);
    let devices = FakeBackend::with_devices(vec![main, phones, input, mono, gone, long_id]);
    let (backend, _, _, _) = backend_with_devices(&root, store, devices);

    let state = backend.state();
    assert_eq!(
        state
            .output
            .as_ref()
            .map(|output| output.device_id.as_str()),
        Some("main")
    );
    let outputs = state.outputs.expect("output list");
    assert_eq!(
        outputs
            .iter()
            .map(|output| output.device_id.as_str())
            .collect::<Vec<_>>(),
        ["main", "phones"]
    );
    assert_eq!(outputs[1].sample_rate_hz, 44_100);
    assert_eq!(outputs[1].channels, 2);
    let _ = fs::remove_dir_all(root);
}

#[test]
pub(super) fn phone_volume_and_mute_refuse_an_idle_output_without_controls() {
    let (root, store) = temp_store();
    let mut device = sample_output("hdmi", "TV");
    device.is_default_output = true;
    device.volume = None;
    device.mute = None;
    let devices = FakeBackend::with_devices(vec![device]);
    let (backend, control, _, volume) = backend_with_devices(&root, store, devices);

    let error = backend.set_volume(40.0).unwrap_err();
    assert!(
        error
            .message
            .contains("no volume control while Neutrafi is out of the audio path"),
        "{}",
        error.message
    );
    let error = backend.set_mute(true).unwrap_err();
    assert!(
        error
            .message
            .contains("no mute control while Neutrafi is out of the audio path"),
        "{}",
        error.message
    );
    assert_eq!(control.lock().unwrap().software_volume(), 1.0);
    assert!(!control.lock().unwrap().software_muted());
    assert!(volume.lock().unwrap().is_empty());
    let state = backend.state();
    assert_eq!(state.volume, 100.0);
    assert!(!state.mute);
    let _ = fs::remove_dir_all(root);
}

#[test]
pub(super) fn backend_drives_the_live_correction_stage_and_reports_it() {
    let (root, store) = temp_store();
    let (backend, control, events) = backend_with_correction(&root, store);
    let mut runtime = control
        .lock()
        .unwrap()
        .prepare_session(48_000)
        .expect("session");

    backend.set_volume(72.5).unwrap();
    backend.set_mute(true).unwrap();
    assert!(backend.bypass_hold().unwrap());
    assert!(
        !backend.bypass_hold().unwrap(),
        "a second hold did not start the bypass"
    );

    let state = backend.state();
    assert_eq!(state.volume, 72.5);
    assert!(state.mute);
    assert!(state.bypassed);
    assert!(state.neutrafi_enabled, "a bypass never turns Neutrafi off");
    assert!(state.headroom_db <= 0.0);
    assert_eq!(
        events.lock().unwrap().last().map(|event| event.bypassed),
        Some(true)
    );
    // The hold is an atomic on the live stage, not a bank rebuild.
    let held_build = runtime.consumer.read().build_id();

    backend.set_neutrafi(false).unwrap();
    let state = backend.state();
    assert!(!state.neutrafi_enabled);
    assert!(
        state.bypassed,
        "turning Neutrafi off leaves the hold visible"
    );
    let published = *runtime.consumer.read();
    assert!(
        !published.enabled(),
        "the live correction bank must follow the phone switch"
    );
    assert_ne!(published.build_id(), held_build);
    assert!(!events.lock().unwrap().last().unwrap().settings.enabled);

    backend.bypass_release().unwrap();
    assert!(!backend.state().bypassed);
    assert!(!backend.state().neutrafi_enabled);

    // A change made by the desktop UI (here directly on the shared
    // control) is reported to the phone without a phone command.
    control.lock().unwrap().set_bypass(true);
    assert!(backend.state().bypassed);
    control.lock().unwrap().set_bypass(false);
    control.lock().unwrap().clear_session();
    let _ = fs::remove_dir_all(root);
}

#[test]
pub(super) fn backend_switches_profiles_and_applies_their_correction() {
    let (root, store) = temp_store();
    let mut headphone = store.get("flat").unwrap();
    headphone.id = "headphone-test".to_string();
    headphone.name = "Headphone test".to_string();
    headphone.correction = Correction::Headphone(nf_profile::HeadphoneCorrection {
        model_name: "Test".to_string(),
        source: "user.txt".to_string(),
        file_sha256: "a".repeat(64),
        kind: nf_profile::HeadphoneCorrectionKind::Parametric,
        bands: vec![ParametricBand {
            enabled: true,
            kind: FilterKind::Peaking,
            frequency_hz: 2_000.0,
            gain_db: -3.0,
            q: 1.0,
            channel: Channel::Both,
        }],
        points: Vec::new(),
        preamp_db: 0.0,
    });
    store.save(&headphone).unwrap();

    let (backend, control, events) = backend_with_correction(&root, store.clone());
    control.lock().unwrap().restore(
        crate::correction_commands::SoundStore::new(root.join("sound.json")),
        store,
        Some("dac"),
        Default::default,
    );
    let switched = Arc::new(Mutex::new(0_usize));
    let count = Arc::clone(&switched);
    let backend = backend.with_profile_events(Arc::new(move || {
        *count.lock().unwrap() += 1;
    }));
    let before = backend.state();
    assert_eq!(before.active_profile_id.as_deref(), Some("flat"));
    assert_eq!(
        before
            .profiles
            .iter()
            .find(|profile| profile.id == "flat")
            .map(|profile| profile.kind),
        Some(ProfileKind::None)
    );

    backend.switch_profile("flat").unwrap();
    assert_eq!(
        *switched.lock().unwrap(),
        1,
        "profile activation is announced"
    );
    let after = backend.state();
    assert_eq!(after.active_profile_id.as_deref(), Some("flat"));
    assert!(after.neutrafi_enabled, "Flat leaves the switch alone");
    assert_eq!(after.correction_name, None);
    assert_eq!(control.lock().unwrap().snapshot().stage_count, 0);

    backend.set_neutrafi(false).unwrap();
    backend.switch_profile("headphone-test").unwrap();
    assert!(
        !backend.state().neutrafi_enabled,
        "a corrected profile leaves the switch alone too"
    );
    backend.set_neutrafi(true).unwrap();
    let headphone_state = backend.state();
    assert_eq!(
        headphone_state.active_profile_id.as_deref(),
        Some("headphone-test")
    );
    assert!(headphone_state.neutrafi_enabled);
    let played = headphone_state.correction_name.as_deref();
    assert_eq!(played, Some("Headphone test"), "the phone names it");
    assert!(!headphone_state.eq_heard);
    let snapshot = control.lock().unwrap().snapshot();
    assert_eq!(snapshot.settings.source, CorrectionSource::Headphone);
    assert_eq!(snapshot.settings.bands.len(), 1);
    assert_eq!(
        events
            .lock()
            .unwrap()
            .last()
            .map(|event| event.settings.bands.len()),
        Some(1)
    );

    assert!(backend.switch_profile("missing").is_err());
    assert_eq!(
        *switched.lock().unwrap(),
        2,
        "a refused profile change does not announce one"
    );

    // The phone shows the profile of the output that plays, and changes only that one.
    let playing = |output: &str| {
        control.lock().unwrap().play_on(output);
        backend.state().active_profile_id
    };
    assert_eq!(playing("speakers").as_deref(), Some("flat"));
    assert_eq!(playing("dac").as_deref(), Some("headphone-test"));
    backend.switch_profile("flat").unwrap();
    playing("speakers");
    backend.switch_profile("headphone-test").unwrap();
    assert_eq!(playing("dac").as_deref(), Some("flat"));
    assert_eq!(playing("speakers").as_deref(), Some("headphone-test"));
    let _ = fs::remove_dir_all(root);
}

#[test]
pub(super) fn backend_forwards_status_changes() {
    let (root, store) = temp_store();
    let (backend, _, _) = backend_with_correction(&root, store);
    let changes = Arc::new(Mutex::new(0_usize));
    let count = Arc::clone(&changes);
    let backend = backend.with_status_events(Arc::new(move || {
        *count.lock().unwrap() += 1;
    }));
    backend.status_changed();
    assert_eq!(*changes.lock().unwrap(), 1);
    let _ = fs::remove_dir_all(root);
}

#[test]
pub(super) fn survey_join_reports_not_active_without_an_active_survey() {
    let (root, store) = temp_store();
    let (backend, _, _) = backend_with_correction(&root, store);
    let error = backend
        .join_survey("phone-test", None, SurveyRole::PhoneMic)
        .unwrap_err();
    assert_eq!(error.code, nf_remote_proto::ErrorCode::SurveyNotActive);
    let _ = fs::remove_dir_all(root);
}

#[test]
fn a_phone_gets_an_answer_while_macos_waits_for_the_user() {
    let (root, store) = temp_store();
    let devices = usb_output();
    let (mut backend, control, _, volume) = backend_with_devices(&root, store, devices.clone());
    let waiting = || {
        Err(crate::CommandError::new(
            "audio.permission",
            crate::audio_start::WAITING,
        ))
    };
    backend.devices_ready = waiting;
    let unknown = backend.state();
    assert!(unknown.output.is_none(), "no device answered yet");

    backend.devices_ready = || Ok(());
    assert_eq!(backend.state().volume, 50.0);
    backend.devices_ready = waiting;
    devices.set_volume("dac", 0.9).unwrap();
    let last_known = backend.state();
    assert_eq!(last_known.volume, 50.0, "no device was read");
    assert_eq!(
        last_known.output.expect("last known output").device_id,
        "dac"
    );
    assert!(last_known.neutrafi_enabled);
    control.lock().unwrap().set_bypass(true);
    assert!(backend.state().bypassed, "our own state is always current");

    let refused = backend.set_volume(10.0).expect_err("refused at once");
    assert_eq!(refused.message, crate::audio_start::WAITING);
    assert!(backend.set_mute(true).is_err());
    assert_eq!(devices.get_volume("dac").unwrap().unwrap().level, 0.9);
    assert!(volume.lock().unwrap().is_empty());
    let _ = fs::remove_dir_all(root);
}
