//! Settings that change while the output moves or a measurement runs.

use super::*;
use crate::correction_commands::CorrectionControl;
use crate::windows_audio::{follow_output, publish_live, set_measurement_suspended};

struct ResetSuspend;

impl Drop for ResetSuspend {
    fn drop(&mut self) {
        set_measurement_suspended(false);
    }
}

#[test]
fn a_publish_while_measurement_is_suspended_stays_off_until_restored() {
    let _guard = SERIAL.lock().unwrap_or_else(|p| p.into_inner());
    let _reset = ResetSuspend;
    set_measurement_suspended(false);
    let dir = temp("suspend");
    let platform = Arc::new(FakePlatform::new(&dir));
    let session = WindowsLiveSession::start_on(
        platform.clone(),
        params(-6.0),
        platform.notify(),
        Duration::from_secs(2),
    )
    .expect("start");
    let settings_path = paths_for(&dir, OUT_A).settings;
    set_measurement_suspended(true);
    publish_live(params(-9.0));
    assert!(wait_for(1500, || {
        read_settings(&settings_path).is_some_and(|params| !params.process)
    }));
    let suspended = read_settings(&settings_path).expect("suspended settings");
    assert_eq!(suspended.eq.preamp_db, -9.0);

    set_measurement_suspended(false);
    publish_live(params(-9.0));
    assert!(wait_for(1500, || {
        read_settings(&settings_path).is_some_and(|params| params.process)
    }));
    session.stop();
    let _ = fs::remove_dir_all(dir);
}

fn eq(preamp_db: f32) -> nf_eq::GlobalEq {
    params(preamp_db).eq
}

/// A session on the first output, and the control side its settings come from.
fn session_with_control(
    platform: &Arc<FakePlatform>,
) -> (WindowsLiveSession, Arc<Mutex<CorrectionControl>>) {
    let mut control = CorrectionControl::default();
    control.set_eq(eq(-3.0));
    let session = WindowsLiveSession::start_on(
        platform.clone(),
        control.live_params(),
        platform.notify(),
        Duration::from_secs(2),
    )
    .expect("start");
    (session, Arc::new(Mutex::new(control)))
}

#[test]
fn a_change_made_while_the_output_moves_plays_on_the_new_output() {
    let _guard = SERIAL.lock().unwrap_or_else(|p| p.into_inner());
    let dir = temp("change-while-moving");
    let platform = Arc::new(FakePlatform::new(&dir));
    platform.set_setup(OUT_B, SetupState::SetUp);
    let (session, control) = session_with_control(&platform);

    platform.set_output(Some(output(OUT_B, "USB DAC")));
    let changed = Arc::clone(&control);
    *platform.during_look.lock().unwrap() = Some(Box::new(move || {
        changed.lock().unwrap().set_eq(eq(-9.0));
    }));
    follow_output(&session, &control).expect("follow");
    let settings = paths_for(&dir, OUT_B).settings;
    assert!(
        wait_for(1500, || {
            read_settings(&settings).is_some_and(|params| params.eq.preamp_db == -9.0)
        }),
        "the newest settings must reach the new output"
    );
    session.stop();
    let _ = fs::remove_dir_all(dir);
}

#[test]
fn each_output_gets_its_own_sound() {
    let _guard = SERIAL.lock().unwrap_or_else(|p| p.into_inner());
    let dir = temp("own-sound");
    let platform = Arc::new(FakePlatform::new(&dir));
    platform.set_setup(OUT_B, SetupState::SetUp);
    let (session, control) = session_with_control(&platform);
    // The session started just after the output changed: no other output now.
    assert!(follow_output(&session, &control).expect("follow"));
    assert!(!follow_output(&session, &control).expect("follow"));
    control.lock().unwrap().set_eq_of(OUT_B, eq(-9.0));
    let preamp =
        |id| read_settings(&paths_for(&dir, id).settings).map(|params| params.eq.preamp_db);
    assert_eq!((preamp(OUT_A), preamp(OUT_B)), (Some(-3.0), None));

    platform.set_output(Some(output(OUT_B, "USB DAC")));
    assert!(follow_output(&session, &control).expect("follow"));
    assert_eq!((preamp(OUT_A), preamp(OUT_B)), (Some(-3.0), Some(-9.0)));

    // An output that is not set up plays its own sound as soon as it is.
    platform.set_output(Some(output(OUT_C, "Headphones")));
    assert!(follow_output(&session, &control).expect("follow"));
    assert_eq!((preamp(OUT_B), preamp(OUT_C)), (Some(-9.0), None));
    platform.set_setup(OUT_C, SetupState::SetUp);
    assert!(!follow_output(&session, &control).expect("follow"));
    assert_eq!((preamp(OUT_B), preamp(OUT_C)), (Some(-9.0), Some(0.0)));
    session.stop();
    let _ = fs::remove_dir_all(dir);
}

#[test]
fn an_output_that_appears_during_a_measurement_stays_uncorrected() {
    let _guard = SERIAL.lock().unwrap_or_else(|p| p.into_inner());
    let _reset = ResetSuspend;
    let dir = temp("move-while-measuring");
    let platform = Arc::new(FakePlatform::new(&dir));
    platform.set_setup(OUT_B, SetupState::SetUp);
    let (session, control) = session_with_control(&platform);

    set_measurement_suspended(true);
    platform.set_output(Some(output(OUT_B, "USB DAC")));
    follow_output(&session, &control).expect("follow");
    let written = read_settings(&paths_for(&dir, OUT_B).settings).expect("settings");
    assert!(!written.process, "the sweep must not pass the correction");
    session.stop();
    let _ = fs::remove_dir_all(dir);
}

#[test]
fn a_measurement_on_a_silent_output_waits_for_the_settings_only() {
    let _guard = SERIAL.lock().unwrap_or_else(|p| p.into_inner());
    let _reset = ResetSuspend;
    let dir = temp("silent-output");
    let platform = Arc::new(FakePlatform::new(&dir));
    let (session, control) = session_with_control(&platform);
    let paths = paths_for(&dir, OUT_A);
    // The effect ran before and unlocked when the last sound ended.
    fs::write(&paths.state, EffectState::unlocked().to_bytes().unwrap()).expect("state");

    set_measurement_suspended(true);
    crate::windows_audio::publish_current(&control);
    let started = Instant::now();
    session.wait_processing(false, Duration::from_secs(1));
    assert!(
        started.elapsed() < Duration::from_millis(700),
        "nothing plays, so nothing has to stop: {:?}",
        started.elapsed()
    );

    // An effect that loads for the sweep reads this file, so it must be written by now.
    set_measurement_suspended(false);
    crate::windows_audio::publish_current(&control);
    session.wait_processing(true, Duration::from_secs(1));
    assert!(read_settings(&paths.settings).expect("settings").process);
    fs::remove_file(&paths.state).expect("no report");
    set_measurement_suspended(true);
    crate::windows_audio::publish_current(&control);
    session.wait_processing(false, Duration::from_secs(1));
    assert!(!read_settings(&paths.settings).expect("settings").process);
    session.stop();
    let _ = fs::remove_dir_all(dir);
}
