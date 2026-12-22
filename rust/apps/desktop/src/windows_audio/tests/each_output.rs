//! Every output that has the effect plays its own sound, default or not.

use super::*;
use crate::app_state::AppState;
use crate::correction_commands::tests::room_profile;
use crate::correction_commands::{CorrectionControl, OldSound, SoundStore};
use crate::profile_store::ProfileStore;
use crate::windows_audio::{follow_output, sound_of};
use nf_live::{Route, RouteMode};
use std::sync::MutexGuard;

pub(super) fn eq(preamp_db: f32) -> nf_eq::GlobalEq {
    params(preamp_db).eq
}

pub(super) fn settings_of(dir: &Path, id: &str) -> Option<LiveParams> {
    read_settings(&paths_for(dir, id).settings)
}

/// A session as the app starts it on the default output, which has an EQ.
pub(super) fn session_of(platform: &Arc<FakePlatform>) -> (WindowsLiveSession, Arc<AppState>) {
    let state = Arc::new(AppState::default());
    {
        let mut control = state.correction.lock().unwrap();
        control.play_on(OUT_A);
        control.set_eq(eq(-3.0));
    }
    let asked = Arc::clone(&state);
    let session = WindowsLiveSession::start_on(
        platform.clone(),
        Arc::new(move |output| sound_of(&asked, output)),
        platform.notify(),
        Duration::from_secs(2),
    )
    .expect("start");
    (session, state)
}

/// Two outputs with the effect, "Speakers" by default and "USB DAC", which has
/// an EQ of its own.
struct Two {
    dir: PathBuf,
    platform: Arc<FakePlatform>,
    session: WindowsLiveSession,
    state: Arc<AppState>,
}

impl Two {
    fn new(name: &str) -> Self {
        let dir = temp(name);
        let platform = Arc::new(FakePlatform::new(&dir));
        platform.set_setup(OUT_B, SetupState::SetUp);
        let (session, state) = session_of(&platform);
        let two = Self {
            dir,
            platform,
            session,
            state,
        };
        two.control().set_eq_of(OUT_B, eq(-9.0));
        two.settled(OUT_B, "the first EQ");
        two
    }

    fn control(&self) -> MutexGuard<'_, CorrectionControl> {
        self.state.correction.lock().unwrap()
    }

    /// The effect of `id` gets what the app wants it to play now.
    fn settled(&self, id: &str, after: &str) {
        let wanted = self.state.live_params_of(id);
        assert!(
            wait_for(1500, || settings_of(&self.dir, id).as_ref()
                == Some(&wanted)),
            "{after}: {:?}",
            settings_of(&self.dir, id)
        );
    }

    fn written_at(&self, id: &str) -> SystemTime {
        let settings = fs::metadata(paths_for(&self.dir, id).settings).expect("settings");
        settings.modified().expect("time")
    }

    /// The routes in use, as the Outputs page hands them over. `in_use` is the
    /// output that was chosen; the other one may still play.
    fn use_routes(&self, routes: &[(&str, Route)], in_use: &str) {
        let routes = routes.iter().map(|(id, route)| ((*id).to_string(), *route));
        self.control().set_routes(routes.collect(), Some(in_use));
    }

    /// Makes another output the default one, as Windows does.
    fn plays_on(&self, id: &str, name: &str) {
        self.platform.set_output(Some(output(id, name)));
        assert!(follow_output(&self.session, &self.state.correction).expect("follow"));
    }

    fn end(self) {
        self.session.stop();
        let _ = fs::remove_dir_all(self.dir);
    }
}

fn quieter(trim_db: f32) -> Route {
    Route {
        trim_db,
        ..Route::default()
    }
}

/// Longer than the writer needs for a change.
fn a_moment() {
    std::thread::sleep(Duration::from_millis(100));
}

#[test]
fn every_output_with_the_effect_plays_its_own_sound() {
    let _guard = SERIAL.lock().unwrap_or_else(|p| p.into_inner());
    let two = Two::new("own-sound");
    let speakers = settings_of(&two.dir, OUT_A).expect("speakers");
    let dac = settings_of(&two.dir, OUT_B).expect("dac");
    assert_eq!((speakers.eq, speakers.process), (eq(-3.0), true));
    assert_eq!((dac.eq, dac.process), (eq(-9.0), true));

    // One that nobody ever changed passes sound through untouched.
    two.platform.set_setup(OUT_C, SetupState::SetUp);
    assert!(!follow_output(&two.session, &two.state.correction).expect("follow"));
    assert!(!settings_of(&two.dir, OUT_C).expect("headphones").process);
    two.control().set_eq_of(OUT_C, eq(-1.0));
    two.settled(OUT_C, "its first EQ");
    assert!(settings_of(&two.dir, OUT_C).expect("headphones").process);
    two.end();
}

#[test]
fn the_new_default_output_has_its_sound_before_it_is_the_default() {
    let _guard = SERIAL.lock().unwrap_or_else(|p| p.into_inner());
    let two = Two::new("move");
    two.control().set_audition(Some(eq(-6.0)));
    two.settled(OUT_A, "an A/B");
    let written = two.written_at(OUT_B);
    two.plays_on(OUT_B, "USB DAC");
    two.settled(OUT_A, "the A/B ended with the move");
    assert_eq!(settings_of(&two.dir, OUT_A).expect("speakers").eq, eq(-3.0));
    a_moment();
    assert_eq!(two.written_at(OUT_B), written, "it had its sound already");
    assert_eq!(two.platform.releases.load(Ordering::SeqCst), 0);

    // A bypass is on the output that plays, and goes with the sound.
    let bypassed = |id| settings_of(&two.dir, id).expect("settings").bypassed;
    two.control().set_bypass(true);
    two.settled(OUT_B, "bypass");
    a_moment();
    assert_eq!((bypassed(OUT_A), bypassed(OUT_B)), (false, true));
    two.plays_on(OUT_A, "Speakers");
    two.settled(OUT_A, "the way back");
    two.settled(OUT_B, "the way back");
    assert_eq!((bypassed(OUT_A), bypassed(OUT_B)), (true, false));
    two.end();
}

#[test]
fn an_edit_reaches_only_the_output_it_is_made_for() {
    let _guard = SERIAL.lock().unwrap_or_else(|p| p.into_inner());
    let two = Two::new("edit");
    let speakers = two.written_at(OUT_A);
    let tilt = nf_profile::TargetRef::from_preset(nf_target::TargetPreset::GentleTilt);
    two.control().set_eq_of(OUT_B, eq(-7.0));
    two.settled(OUT_B, "EQ");
    two.control().set_target_of(OUT_B, tilt);
    two.settled(OUT_B, "target");
    let correction = room_profile("Desk");
    two.control()
        .set_correction(OUT_B, &correction)
        .expect("correction");
    // A look at the other output, as the window takes it.
    assert_eq!(two.control().snapshot_of(OUT_B).stage_count, 0);
    a_moment();
    assert_eq!(two.written_at(OUT_A), speakers, "the speakers play on");

    let dac = settings_of(&two.dir, OUT_B).expect("dac");
    assert_eq!(dac.eq, eq(-7.0));
    assert!(!dac.target.is_empty());
    two.control().set_eq(eq(-2.0));
    two.settled(OUT_A, "EQ of the speakers");
    assert_eq!(settings_of(&two.dir, OUT_B), Some(dac));
    two.end();
}

#[test]
fn the_switch_and_a_profile_reach_every_output() {
    let _guard = SERIAL.lock().unwrap_or_else(|p| p.into_inner());
    let two = Two::new("everywhere");
    let profiles = ProfileStore::new(two.dir.join("profiles"));
    profiles.ensure_seeded().expect("seed");
    let mut desk = room_profile("Desk");
    profiles.save(&desk).expect("save");
    two.control().restore(
        SoundStore::new(two.dir.join("sound.json")),
        profiles.clone(),
        Some(OUT_A),
        OldSound::default,
    );
    two.control().set_correction(OUT_B, &desk).expect("desk");
    two.settled(OUT_B, "correction");
    let bands = || {
        settings_of(&two.dir, OUT_B)
            .expect("dac")
            .correction
            .bands
            .len()
    };
    let all = bands();
    assert!(all > 1);

    if let nf_profile::Correction::Room(room) = &mut desk.correction {
        room.bands.pop();
    }
    profiles.save(&desk).expect("save");
    assert!(!two.control().profile_changed(&desk).expect("waits"));
    two.settled(OUT_B, "another design");
    assert_eq!(bands(), all - 1);

    two.control().set_enabled(false).expect("off");
    two.settled(OUT_B, "off");
    let off = settings_of(&two.dir, OUT_B).expect("dac");
    assert!(!off.process && !off.correction.enabled);
    two.control().set_enabled(true).expect("on");
    two.settled(OUT_B, "on");
    assert!(settings_of(&two.dir, OUT_B).expect("dac").process);

    two.control().forget_profile(&desk.id);
    two.settled(OUT_B, "a deleted profile");
    assert_eq!(bands(), 0);
    two.end();
}

#[test]
fn a_forgotten_output_plays_the_original_sound() {
    let _guard = SERIAL.lock().unwrap_or_else(|p| p.into_inner());
    let two = Two::new("forget");
    assert!(settings_of(&two.dir, OUT_B).expect("dac").process);
    two.control().forget_output(OUT_B);
    two.settled(OUT_B, "forgotten");
    assert!(!settings_of(&two.dir, OUT_B).expect("dac").process);
    two.end();
}

#[test]
fn a_route_reaches_only_the_output_it_is_made_for() {
    let _guard = SERIAL.lock().unwrap_or_else(|p| p.into_inner());
    let two = Two::new("route");
    let speakers = two.written_at(OUT_A);
    // Saved, changed and deleted, while the speakers are the default output.
    for route in [
        quieter(-6.0),
        Route {
            channels: [2, 3],
            mode: RouteMode::Swap,
            trim_db: -3.3,
            balance: 10,
        },
        Route::default(),
    ] {
        two.use_routes(&[(OUT_B, route)], OUT_A);
        two.settled(OUT_B, "a route");
        // Read with the parser of the effect: one file carries both.
        let dac = settings_of(&two.dir, OUT_B).expect("dac");
        assert_eq!((dac.route, dac.eq), (route, eq(-9.0)));
    }
    a_moment();
    assert_eq!(two.written_at(OUT_A), speakers, "the speakers play on");
    two.end();
}

#[test]
fn a_route_needs_neither_correction_nor_a_sound_of_its_own() {
    let _guard = SERIAL.lock().unwrap_or_else(|p| p.into_inner());
    let two = Two::new("route-alone");
    two.platform.set_setup(OUT_C, SetupState::SetUp);
    assert!(!follow_output(&two.session, &two.state.correction).expect("follow"));
    let processes = |id| settings_of(&two.dir, id).expect("settings").process;
    assert!(!processes(OUT_C));
    two.use_routes(&[(OUT_B, quieter(-6.0)), (OUT_C, quieter(-6.0))], OUT_A);
    two.settled(OUT_C, "a route of an output nobody used");
    assert!(processes(OUT_C));

    two.control().set_enabled(false).expect("off");
    for id in [OUT_B, OUT_C] {
        two.settled(id, "off");
        assert!(processes(id), "a route is not part of Correction");
    }
    two.use_routes(&[], OUT_A);
    for id in [OUT_B, OUT_C] {
        two.settled(id, "no route");
        assert!(!processes(id), "nothing to play");
    }
    two.end();
}

#[test]
fn an_ab_of_two_routes_writes_the_outputs_it_is_about() {
    let _guard = SERIAL.lock().unwrap_or_else(|p| p.into_inner());
    let two = Two::new("route-ab");
    let (loud, soft, dac) = (quieter(-1.0), quieter(-8.0), quieter(-4.0));
    let route_of = |id| settings_of(&two.dir, id).expect("settings").route;
    two.use_routes(&[(OUT_A, loud), (OUT_B, dac)], OUT_A);
    two.settled(OUT_A, "the first route");
    two.settled(OUT_B, "the route of the other output");

    // Two routes of the speakers.
    let written = two.written_at(OUT_B);
    two.use_routes(&[(OUT_A, soft), (OUT_B, dac)], OUT_A);
    two.settled(OUT_A, "the second route");
    assert_eq!(route_of(OUT_A), soft);
    a_moment();
    assert_eq!(two.written_at(OUT_B), written);

    // A route of the DAC. The speakers keep theirs until the sound has left them.
    two.use_routes(&[(OUT_A, loud), (OUT_B, dac)], OUT_B);
    a_moment();
    assert_eq!((route_of(OUT_A), route_of(OUT_B)), (soft, dac));
    two.plays_on(OUT_B, "USB DAC");
    two.settled(OUT_A, "the sound left");
    a_moment();
    assert_eq!((route_of(OUT_A), route_of(OUT_B)), (loud, dac));
    assert_eq!(two.written_at(OUT_B), written, "it had its route already");
    two.end();
}

#[test]
fn an_output_that_goes_leaves_the_other_one_alone() {
    let _guard = SERIAL.lock().unwrap_or_else(|p| p.into_inner());
    let two = Two::new("goes");
    let releases = || two.platform.releases.load(Ordering::SeqCst);
    let speakers = two.written_at(OUT_A);
    let follow = || follow_output(&two.session, &two.state.correction).expect("follow");
    // Unplugged, or its effect was taken off by a driver update.
    two.platform.set_setup(OUT_B, SetupState::NoOutput);
    assert!(!follow());
    assert_eq!(releases(), 1);
    // An edit meanwhile is saved.
    two.control().set_eq_of(OUT_B, eq(-5.0));
    a_moment();
    assert_eq!(settings_of(&two.dir, OUT_B).expect("dac").eq, eq(-9.0));

    two.platform.set_setup(OUT_B, SetupState::SetUp);
    assert!(!follow());
    assert_eq!(settings_of(&two.dir, OUT_B).expect("dac").eq, eq(-5.0));

    // Windows gives an output on another port a new id: a new output.
    two.platform.set_setup(OUT_B, SetupState::NoOutput);
    two.platform.set_setup(OUT_C, SetupState::SetUp);
    two.plays_on(OUT_C, "USB DAC");
    assert_eq!(settings_of(&two.dir, OUT_C).expect("new").eq, eq(0.0));
    assert_eq!(two.control().sound_of(OUT_B).eq, eq(-5.0));
    two.control().copy_sound(OUT_B, OUT_C);
    two.settled(OUT_C, "Copy from");
    assert_eq!(settings_of(&two.dir, OUT_C).expect("new").eq, eq(-5.0));

    assert_eq!(two.written_at(OUT_A), speakers);
    assert_eq!(releases(), 2);
    two.end();
}

#[test]
fn an_output_plays_its_sound_beside_a_default_one_without_the_effect() {
    let _guard = SERIAL.lock().unwrap_or_else(|p| p.into_inner());
    let dir = temp("beside");
    let platform = Arc::new(FakePlatform::new(&dir));
    let not_set_up = SetupState::NotSetUp {
        output_id: OUT_A.to_string(),
        output_name: "Speakers".to_string(),
    };
    platform.set_setup(OUT_A, not_set_up);
    platform.set_setup(OUT_B, SetupState::SetUp);
    WindowsLiveSession::probe_on(platform.as_ref()).expect("a session can start");
    let (session, state) = session_of(&platform);
    state.correction.lock().unwrap().set_eq_of(OUT_B, eq(-9.0));
    assert!(wait_for(1500, || {
        settings_of(&dir, OUT_B).is_some_and(|settings| settings.eq == eq(-9.0))
    }));
    assert!(!paths_for(&dir, OUT_A).lock.exists());
    assert_eq!(session.info().state.code(), "not_set_up");
    assert!(!session.is_running(), "nothing is corrected by default");

    platform.set_setup(OUT_A, SetupState::SetUp);
    assert!(!follow_output(&session, &state.correction).expect("follow"));
    assert_eq!(settings_of(&dir, OUT_A).expect("settings").eq, eq(-3.0));
    assert_eq!(session.info().state, LiveState::Ready);
    session.stop();
    let _ = fs::remove_dir_all(dir);
}

#[test]
fn a_closed_app_lets_go_of_every_output() {
    let _guard = SERIAL.lock().unwrap_or_else(|p| p.into_inner());
    let two = Two::new("closed");
    let written = two.written_at(OUT_B);
    let Two {
        dir,
        platform,
        session,
        state,
    } = two;
    session.stop();
    assert_eq!(platform.releases.load(Ordering::SeqCst), 2);
    // Nobody holds the lock now, so nothing may write the file either.
    state.correction.lock().unwrap().set_eq_of(OUT_B, eq(-1.0));
    a_moment();
    let settings = fs::metadata(paths_for(&dir, OUT_B).settings).expect("settings");
    assert_eq!(settings.modified().expect("time"), written);
    let _ = fs::remove_dir_all(dir);
}
