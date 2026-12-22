use super::*;

fn volume(levels: &[f32], mute: bool) -> SinkVolume {
    SinkVolume {
        volumes: levels.to_vec(),
        mute,
    }
}

#[test]
fn props_round_trip_keeps_the_channel_volumes_and_mute() {
    let bytes = props_pod(&volume(&[0.3, 0.6], false)).expect("pod");
    let props = read_props(&bytes).expect("props");
    assert_eq!(props.volumes, Some(vec![0.3, 0.6]));
    assert_eq!(props.mute, Some(false));
}

#[test]
fn soft_volume_is_unity_and_soft_mute_follows_mute() {
    let bytes = props_pod(&volume(&[0.3, 0.6], false)).expect("pod");
    let props = read_props(&bytes).expect("props");
    assert_eq!(props.soft_volumes, Some(vec![1.0, 1.0]));
    assert_eq!(props.soft_mute, Some(false));
}

#[test]
fn soft_volume_is_silent_when_muted_or_a_channel_is_zero() {
    let muted = read_props(&props_pod(&volume(&[0.5, 0.5], true)).expect("pod")).expect("props");
    assert_eq!(muted.soft_volumes, Some(vec![0.0, 0.0]));
    assert_eq!(muted.soft_mute, Some(true));
    assert_eq!(muted.mute, Some(true));

    let zero = read_props(&props_pod(&volume(&[0.0, 0.5], false)).expect("pod")).expect("props");
    assert_eq!(zero.soft_volumes, Some(vec![0.0, 1.0]));
}

#[test]
fn read_props_rejects_bytes_that_are_not_an_object() {
    assert_eq!(read_props(&[1, 2, 3]), None);
}

#[test]
fn same_ignores_differences_below_the_epsilon() {
    assert!(volume(&[0.3], false).same(&volume(&[0.3 + 5e-5], false)));
    assert!(!volume(&[0.3], false).same(&volume(&[0.31], false)));
    assert!(!volume(&[0.3], false).same(&volume(&[0.3], true)));
    assert!(!volume(&[0.3], false).same(&volume(&[0.3, 0.3], false)));
}

/// The linear channel volume of a device level on `pactl`'s 0..=1 scale.
fn at_level(level: f32) -> SinkVolume {
    volume(&[level.powi(3), level.powi(3)], false)
}

#[test]
fn every_whole_percent_is_a_different_volume() {
    for percent in 0..100_u8 {
        let level = f32::from(percent) / 100.0;
        assert!(
            !at_level(level).same(&at_level(level + 0.01)),
            "{percent} % and the next percent count as the same volume"
        );
    }
}

#[test]
fn a_quiet_level_is_heard_and_only_zero_is_silent() {
    for percent in 1..=100_u8 {
        let quiet = at_level(f32::from(percent) / 100.0);
        let props = read_props(&props_pod(&quiet).expect("pod")).expect("props");
        assert_eq!(props.soft_volumes, Some(vec![1.0, 1.0]), "{percent} %");
    }
    let props = read_props(&props_pod(&at_level(0.0)).expect("pod")).expect("props");
    assert_eq!(props.soft_volumes, Some(vec![0.0, 0.0]));
}

#[test]
fn set_writes_only_new_values() {
    let mut level = Level::default();
    assert!(
        level.set(volume(&[0.5], false)),
        "the first value is written"
    );
    assert!(!level.set(volume(&[0.5], false)), "an equal value is not");
    assert!(level.set(volume(&[0.4], false)));
}

#[test]
fn reports_are_ignored_until_the_sink_is_known() {
    let mut level = Level::default();
    let props = read_props(&props_pod(&volume(&[0.2], false)).expect("pod")).expect("props");
    assert_eq!(level.report(props), None);
}

#[test]
fn a_report_of_a_new_level_is_a_user_change_and_an_echo_is_not() {
    let mut level = Level::default();
    level.set(volume(&[0.5, 0.5], false));
    let change = read_props(&props_pod(&volume(&[0.3, 0.3], false)).expect("pod")).expect("props");
    assert_eq!(level.report(change), Some(volume(&[0.3, 0.3], false)));
    let echo = read_props(&props_pod(&volume(&[0.3, 0.3], false)).expect("pod")).expect("props");
    assert_eq!(level.report(echo), None, "the same value is not news again");
}

#[test]
fn a_partial_report_keeps_the_other_key() {
    let mut level = Level::default();
    level.set(volume(&[0.5, 0.5], false));
    let mute_only = Props {
        mute: Some(true),
        ..Props::default()
    };
    assert_eq!(level.report(mute_only), Some(volume(&[0.5, 0.5], true)));
    assert_eq!(level.report(Props::default()), None);
}

#[test]
fn set_after_a_report_is_not_written_back_as_news() {
    let mut level = Level::default();
    level.set(volume(&[0.5], false));
    let report = read_props(&props_pod(&volume(&[0.2], false)).expect("pod")).expect("props");
    assert!(level.report(report).is_some());
    assert!(
        !level.set(volume(&[0.2], false)),
        "the device value is already held"
    );
}
