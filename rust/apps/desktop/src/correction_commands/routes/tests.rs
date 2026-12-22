use crate::correction_commands::tests::room_profile;
use crate::correction_commands::CorrectionControl;
use nf_live::{Route, RouteMode};
use nf_profile::Correction;
use std::collections::BTreeMap;

const SPEAKERS: &str = "usb-speakers";
const HEADPHONES: &str = "bt-headphones";

fn rear() -> Route {
    Route {
        channels: [2, 3],
        mode: RouteMode::Swap,
        trim_db: -6.0,
        balance: 10,
    }
}

fn routes(of: &[(&str, Route)]) -> BTreeMap<String, Route> {
    of.iter()
        .map(|(output, route)| ((*output).to_string(), *route))
        .collect()
}

fn playing(output: &str) -> CorrectionControl {
    let mut control = CorrectionControl::default();
    control.play_on(output);
    control
}

#[test]
fn a_new_route_of_the_output_that_plays_is_heard_at_once() {
    let mut control = playing(SPEAKERS);
    assert!(control.set_routes(routes(&[(SPEAKERS, rear())]), Some(SPEAKERS)));
    assert_eq!(control.live_params().route, rear());
    assert!(control.has_route());
    assert!(!control.set_routes(routes(&[(SPEAKERS, rear())]), Some(SPEAKERS)));

    control.set_routes(routes(&[(SPEAKERS, Route::default())]), Some(SPEAKERS));
    assert_eq!(control.live_params().route, Route::default());
    assert!(!control.has_route(), "a plain route changes nothing");
}

#[test]
fn forgetting_the_sound_of_an_output_leaves_its_route() {
    let mut control = playing(SPEAKERS);
    control.set_routes(routes(&[(SPEAKERS, rear())]), Some(SPEAKERS));
    control.forget_output(SPEAKERS);
    assert_eq!(control.live_params().route, rear());
}

#[test]
fn an_output_brings_its_own_route_when_it_starts_to_play() {
    let mut control = playing(SPEAKERS);
    control.set_routes(routes(&[(SPEAKERS, rear())]), Some(SPEAKERS));
    let quieter = Route {
        trim_db: -3.0,
        ..Route::default()
    };
    // The user chose the headphones, and the speakers still play.
    control.set_routes(routes(&[(HEADPHONES, quieter)]), Some(HEADPHONES));
    assert_eq!(
        control.live_params().route,
        rear(),
        "no jump on the old one"
    );
    assert_eq!(control.live_params_of(HEADPHONES).route, quieter);

    control.play_on(HEADPHONES);
    assert_eq!(control.live_params().route, quieter);
    control.play_on("group-main");
    assert_eq!(control.live_params().route, Route::default(), "a group");
}

#[test]
fn another_profile_leaves_the_route_alone() {
    let mut control = playing(SPEAKERS);
    control.set_routes(routes(&[(SPEAKERS, rear())]), Some(SPEAKERS));
    let room = room_profile("Studio");
    let mut flat = room_profile("Flat");
    flat.correction = Correction::None;
    for profile in [&room, &flat] {
        let before = control.live_params();
        control
            .set_correction(SPEAKERS, profile)
            .expect("the profile plays");
        let now = control.live_params();
        assert_ne!(now, before, "{} is heard", profile.name);
        assert_eq!(now.route, rear(), "{}", profile.name);
    }
}

#[test]
fn a_check_sweep_keeps_only_the_channels_of_the_route() {
    let mut control = playing(SPEAKERS);
    control.set_routes(routes(&[(SPEAKERS, rear())]), Some(SPEAKERS));
    control.set_checking(true);
    let only_channels = Route {
        channels: rear().channels,
        ..Route::default()
    };
    assert_eq!(control.live_params().route, only_channels);
    control.set_routes(routes(&[(SPEAKERS, rear())]), Some(SPEAKERS));
    assert_eq!(control.live_params().route, only_channels, "still checking");
    control.set_checking(false);
    assert_eq!(control.live_params().route, rear());
}
