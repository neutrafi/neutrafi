use super::*;

#[test]
fn audio_starts_by_itself_only_when_explained_and_needed() {
    assert!(starts_by_itself(true, true, false));
    assert!(!starts_by_itself(false, true, false), "macOS would ask");
    assert!(!starts_by_itself(true, false, false));
    assert!(!starts_by_itself(true, true, true));
}

#[test]
fn the_status_says_why_the_last_start_failed_while_the_switch_is_on() {
    let state = AppState::default();
    let set_switch = |on: bool| {
        let mut control = state.correction.lock().unwrap();
        let mut settings = control.snapshot().settings;
        settings.enabled = on;
        control.set_settings(settings).unwrap();
    };
    let error = || live_audio_status(&state).unwrap().start_error;
    set_switch(true);
    remember_failure(Some(&CommandError::new("audio.start", "No output.")));
    assert_eq!(error().as_deref(), Some("No output."));
    set_switch(false);
    assert_eq!(error(), None, "nothing is wrong with a switch that is off");
    set_switch(true);
    remember_failure(Some(&CommandError::new(STEPPED_ASIDE, "Out of the path.")));
    assert_eq!(error(), None);
    remember_failure(Some(&CommandError::new("audio.start", "No output.")));
    remember_failure(None);
    assert_eq!(error(), None);
}

#[test]
fn a_session_that_left_the_output_in_use_starts_again() {
    let output = || Some("airpods".to_string());
    assert!(must_restart(Some(true), false, None, output));
    assert!(!must_restart(Some(false), false, None, output));
    assert!(
        !must_restart(None, false, None, output),
        "audio the user turned off stays off"
    );
}

#[test]
fn a_failed_restart_is_tried_again_only_on_another_output() {
    let headphones = || Some("headphones".to_string());
    let speakers = || Some("speakers".to_string());
    assert!(!must_restart(None, false, Some(headphones()), headphones));
    assert!(must_restart(None, false, Some(headphones()), speakers));
    assert!(must_restart(None, false, Some(None), speakers));
    assert!(!must_restart(None, false, Some(None), || None));
    assert!(
        !must_restart(None, true, Some(headphones()), speakers),
        "a group plays, so audio runs"
    );
}

#[test]
fn a_restart_during_a_start_leaves_its_controls_attached() {
    let state = AppState::default();
    let mut control = state.correction.lock().unwrap();
    let mut runtime = control.prepare_session(48_000).unwrap();
    drop(control);
    std::thread::scope(|threads| {
        let start = crate::audio_start::one_at_a_time().blocking_lock();
        let restart = threads.spawn(|| {
            tauri::async_runtime::block_on(end_session_in_turn(&state)).unwrap();
        });
        std::thread::sleep(std::time::Duration::from_millis(100));
        assert!(!restart.is_finished(), "it waits for the start");
        drop(start);
    });
    state
        .correction
        .lock()
        .unwrap()
        .set_eq(nf_eq::GlobalEq::default());
    let heard = runtime.eq_consumer.read().seq;
    assert!(heard > 0, "an edit reaches the sound");
}

#[cfg(target_os = "linux")]
fn info(passthrough_streams: u32) -> nf_audio_linux::LiveInfo {
    nf_audio_linux::LiveInfo {
        sample_rate: 48_000.0,
        buffer_frames: 256,
        target: "alsa_output.test".to_string(),
        target_description: "Test output".to_string(),
        moved_streams: 1,
        passthrough_streams,
    }
}

#[cfg(target_os = "linux")]
#[test]
fn live_message_names_passthrough_bitstream_apps() {
    assert_eq!(
        live_message(&info(0)),
        "System audio is routed through Neutrafi."
    );
    assert_eq!(
        live_message(&info(1)),
        "System audio is routed through Neutrafi. One app sends a bitstream straight to the device, unchanged."
    );
    assert_eq!(
        live_message(&info(3)),
        "System audio is routed through Neutrafi. 3 apps send a bitstream straight to the device, unchanged."
    );
}
