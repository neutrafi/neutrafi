use super::*;
use crate::shim::double::{calls_after, mac, turn, PLAYER, RECORDER};
use crate::{
    set_excluded_bundles, GroupDestination, GroupSession, MacAudioSession, StereoProcessor,
};

struct Through;

impl StereoProcessor for Through {
    fn process(&mut self, input: &[f32], output: &mut [f32], _frames: usize) {
        output.copy_from_slice(input);
    }
}

fn session() -> MacAudioSession {
    MacAudioSession::start(Box::new(Through)).expect("the double starts")
}

#[test]
fn a_rebuild_mutes_the_apps_from_before_the_old_tap_stops_until_the_new_one_runs() {
    let _turn = turn();
    let session = session();
    // The user excludes an app: the watcher builds the tap again.
    set_excluded_bundles([RECORDER.0.to_string()]);
    assert_eq!(
        calls_after("unmute"),
        ["start", "mute", "rebuild", "unmute"]
    );
    assert_eq!(mac().audible, [RECORDER.1], "an excluded app stays audible");

    // The next one fails and nothing plays: the apps get their sound back.
    mac().broken = vec!["rebuild"];
    mac().calls.clear();
    set_excluded_bundles([PLAYER.0.to_string(), RECORDER.0.to_string()]);
    let calls = calls_after("unmute");
    assert_eq!(calls, ["mute", "rebuild", "unmute"]);
    drop(session);
    set_excluded_bundles([]);
}

#[test]
fn a_rebuild_goes_on_without_the_mute_tap_that_macos_refuses() {
    let _turn = turn();
    let session = session();
    mac().broken = vec!["mute"];
    set_excluded_bundles([RECORDER.0.to_string()]);
    assert_eq!(calls_after("rebuild"), ["start", "mute", "rebuild"]);
    drop(session);
    set_excluded_bundles([]);
}

#[test]
fn a_session_hands_over_silence_to_the_next_one() {
    let _turn = turn();
    set_excluded_bundles([RECORDER.0.to_string()]);
    let muted = session().stop_muted();
    let new = session();
    drop(muted);
    let mut calls = mac().calls.clone();
    // A session that is dropped stops once more.
    calls.dedup();
    assert_eq!(
        calls,
        ["start", "mute", "stop", "start", "unmute"],
        "the apps are silent for the whole change"
    );
    assert_eq!(mac().audible, [RECORDER.1]);
    drop(new);
    set_excluded_bundles([]);
}

#[test]
fn a_group_hands_over_silence_too() {
    let _turn = turn();
    let group = || {
        let destinations = ["speakers", "headphones"].map(|uid| GroupDestination {
            device_uid: uid.to_string(),
            left_channel: 1,
            right_channel: 2,
            trim_db: 0.0,
            muted: false,
        });
        GroupSession::start(destinations.to_vec(), Box::new(Through)).expect("the double starts")
    };
    let muted = group().stop_muted();
    let new = group();
    drop(muted);
    assert_eq!(
        mac().calls,
        ["group start", "mute", "group stop", "group start", "unmute"]
    );
    drop(new);
}

#[test]
fn a_panic_gives_the_apps_their_sound_back() {
    let _turn = turn();
    let result = std::panic::catch_unwind(|| {
        let _muted = MuteGuard::new(&[]);
        panic!("the start panicked");
    });
    assert!(result.is_err());
    assert_eq!(mac().calls, ["mute", "unmute"]);
}

#[test]
fn a_quit_ends_a_guard_that_another_thread_still_holds() {
    let _turn = turn();
    let held = MuteGuard::new(&[]);
    unmute_apps();
    let late = MuteGuard::new(&[]);
    lock(&TAPS).quit = false;
    assert_eq!(mac().calls, ["mute", "unmute"]);
    assert!(late.is_none(), "nobody would drop it");
    drop(held);
    assert_eq!(mac().calls, ["mute", "unmute"], "the tap ends once");
}
