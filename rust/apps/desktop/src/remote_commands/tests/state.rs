//! Everything the desktop can hold must still make a `state` the phone gets:
//! one field over a protocol limit would end the phone's connection.
use super::*;
use nf_remote_proto::{Message, MessageBody};

fn assert_sendable(state: &RemoteState) {
    if let Err(error) = Message::new("s-1", MessageBody::State(state.clone())).to_json() {
        panic!("the phone cannot get this state: {error}");
    }
}

#[test]
fn a_long_profile_name_is_shortened_for_the_phone() {
    let (root, store) = temp_store();
    let mut profile = store.get("flat").unwrap();
    profile.name = "リビングの部屋".repeat(20);
    store.save(&profile).unwrap();
    let (backend, _, _) = backend_with_correction(&root, store);

    let state = backend.state();
    assert_sendable(&state);
    let sent = state
        .profiles
        .iter()
        .find(|sent| sent.id == "flat")
        .unwrap();
    assert_eq!(sent.name.chars().count(), 80);
    assert!(sent.name.ends_with('…'));
    let _ = fs::remove_dir_all(root);
}

#[test]
fn more_profiles_than_the_phone_takes_keep_the_active_one() {
    let (root, store) = temp_store();
    let mut profile = store.get("flat").unwrap();
    for index in 0..140 {
        profile.id = format!("p{index:03}");
        profile.name = format!("Profile {index:03}");
        store.save(&profile).unwrap();
    }
    store
        .publish_active(Some("p139"), &nf_profile::TargetRef::default())
        .unwrap();
    let (backend, _, _) = backend_with_correction(&root, store);

    let state = backend.state();
    assert_sendable(&state);
    assert_eq!(state.profiles.len(), 128);
    assert!(state.profiles.iter().any(|sent| sent.id == "p139"));
    let _ = fs::remove_dir_all(root);
}

#[test]
fn a_non_latin_output_name_reaches_the_phone() {
    let (root, store) = temp_store();
    let mut device = sample_output("dac", &"オーディオ".repeat(20));
    device.is_default_output = true;
    let devices = FakeBackend::with_devices(vec![device]);
    let (backend, _, _, _) = backend_with_devices(&root, store, devices);

    let state = backend.state();
    assert_sendable(&state);
    assert_eq!(state.outputs.unwrap().len(), 1);
    let _ = fs::remove_dir_all(root);
}

#[test]
fn an_output_with_a_long_name_is_shown_with_a_shorter_one() {
    let (root, store) = temp_store();
    let mut device = sample_output("group", &"Living Room Speakers + ".repeat(8));
    device.is_default_output = true;
    let devices = FakeBackend::with_devices(vec![device]);
    let (backend, _, _, _) = backend_with_devices(&root, store, devices);

    let state = backend.state();
    assert_sendable(&state);
    let output = state.output.expect("the output that plays");
    assert_eq!(output.name.chars().count(), 128);
    assert!(output.name.ends_with('…'));
    assert_eq!(state.outputs.unwrap(), vec![output]);
    let _ = fs::remove_dir_all(root);
}

#[test]
fn headroom_beyond_the_wire_range_is_clamped() {
    let (root, store) = temp_store();
    let (backend, control, _) = backend_with_correction(&root, store);
    let mut settings = control.lock().unwrap().snapshot().settings;
    settings.bands[0].gain_db = 15.0;
    settings.bands.push(settings.bands[0].clone());
    control.lock().unwrap().set_settings(settings).unwrap();
    assert!(control.lock().unwrap().snapshot().headroom_db < -24.0);

    let state = backend.state();
    assert_sendable(&state);
    assert_eq!(state.headroom_db, -24.0);
    let _ = fs::remove_dir_all(root);
}

#[test]
fn a_phone_that_has_not_joined_sees_the_open_measurement() {
    let (root, store) = temp_store();
    let (backend, _, _) = backend_with_correction(&root, store);
    assert_eq!(backend.open_survey("dev_1"), None);

    backend.surveys.start(None, Some(9)).unwrap();
    let open = backend.open_survey("dev_1").expect("open measurement");
    assert_eq!((open.point_index, open.point_count), (1, 9));

    backend.surveys.stop(SurveyEndReason::DesktopEnded).unwrap();
    assert_eq!(backend.open_survey("dev_1"), None);
    let _ = fs::remove_dir_all(root);
}
