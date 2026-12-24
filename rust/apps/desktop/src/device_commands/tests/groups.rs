use super::*;
use crate::device_commands::groups::{other_of_compare_pair, watch_group, Fault};
use std::cell::Cell;
use std::time::Instant;

#[test]
fn group_targets_map_routes_to_device_channel_pairs() {
    let settings = group_settings(vec![
        route("main", "dev-a", 1, 2),
        route("near", "box", 4, 3),
    ]);
    let devices = vec![sample_output("dev-a", "Main"), interface("box", 4)];
    let targets = group_targets(&settings, &devices, "group-a").expect("targets");
    assert!(targets.iter().all(|target| target.sample_rate == 48_000.0));
    assert_eq!(
        targets
            .iter()
            .map(|target| (
                target.device_uid.as_str(),
                target.left_channel,
                target.right_channel
            ))
            .collect::<Vec<_>>(),
        vec![("dev-a", 1, 2), ("box", 4, 3)]
    );
    // A saved boost is played at unity; mute is carried through.
    assert_eq!(targets[0].trim_db, 0.0);
    assert!(targets[1].muted);
}

#[test]
fn group_targets_refuse_what_the_engine_would() {
    let code = |settings: &DeviceSettings, devices: &[AudioDevice], id: &str| {
        group_targets(settings, devices, id).unwrap_err().code
    };
    let pair = group_settings(vec![
        route("main", "dev-a", 1, 2),
        route("near", "dev-b", 1, 2),
    ]);
    let both = vec![sample_output("dev-a", "A"), sample_output("dev-b", "B")];
    assert_eq!(code(&pair, &both, "missing"), "outputs.group_not_found");
    assert_eq!(
        code(&pair, &both[..1], "group-a"),
        "outputs.group_device_missing"
    );

    let mut dead = both.clone();
    dead[1].alive = false;
    assert_eq!(
        code(&pair, &dead, "group-a"),
        "outputs.group_device_missing"
    );

    let mut slow = both.clone();
    slow[1].nominal_sample_rate = 44_100.0;
    let error = group_targets(&pair, &slow, "group-a").unwrap_err();
    assert_eq!(error.code, "outputs.group_clock_mismatch");
    assert!(error.message.contains("48.0 kHz and 44.1 kHz"));

    let overlap = group_settings(vec![route("main", "box", 1, 2), route("near", "box", 2, 3)]);
    assert_eq!(
        code(&overlap, &[interface("box", 4)], "group-a"),
        "outputs.group_channels_overlap"
    );

    // A combined device of Audio MIDI Setup is silent inside a group.
    let mut combined = both.clone();
    combined[1].transport = Transport::Aggregate;
    let error = group_targets(&pair, &combined, "group-a").unwrap_err();
    assert_eq!(error.code, "outputs.group_combined_device");
    assert!(error.message.starts_with("B already combines"));

    let mut single = pair.clone();
    single.groups[0].destinations.truncate(1);
    assert_eq!(
        code(&single, &both, "group-a"),
        "outputs.group_destinations"
    );
}

#[test]
fn a_playing_group_drops_a_lost_destination_and_keeps_the_rest() {
    let settings = group_settings(vec![
        route("main", "dev-a", 1, 2),
        route("near", "box", 3, 4),
    ]);
    let devices = vec![sample_output("dev-a", "A"), interface("box", 4)];
    let running = group_targets(&settings, &devices, "group-a").expect("targets");
    assert_eq!(
        group_change(&settings, &devices, "group-a", &running, Fault::None),
        GroupChange::Keep
    );

    // Unplug the box: keep playing on the main pair and say why.
    let (routes, notice) = rebuilt(group_change(
        &settings,
        &devices[..1],
        "group-a",
        &running,
        Fault::None,
    ));
    assert_eq!(routes, vec!["main"]);
    let notice = notice.expect("notice names the lost destination");
    assert!(notice.contains("near cannot play"), "{notice}");
    assert!(notice.ends_with("Playing on the remaining outputs."));

    // Plug it back: rebuild with both and clear the notice.
    let degraded = group_targets(&settings, &devices[..1], "group-a").unwrap_err();
    assert_eq!(degraded.code, "outputs.group_device_missing");
    let (main_only, _) = resolve_group(&settings, &devices[..1], "group-a").expect("main");
    assert_eq!(
        rebuilt(group_change(
            &settings,
            &devices,
            "group-a",
            &main_only,
            Fault::None
        )),
        (vec!["main".to_string(), "near".to_string()], None)
    );

    // Nothing left: stop with the reason.
    match group_change(&settings, &[], "group-a", &running, Fault::None) {
        GroupChange::Stop(reason) => {
            assert!(reason.contains("main cannot play"), "{reason}");
            assert!(reason.ends_with("The group stopped."));
        }
        other => panic!("expected a stop, got {other:?}"),
    }
    assert!(matches!(
        group_change(&settings, &devices, "deleted", &running, Fault::None),
        GroupChange::Stop(_)
    ));
}

#[test]
fn a_playing_group_rebuilds_for_rewiring_and_faults_but_not_for_trims() {
    let settings = group_settings(vec![
        route("main", "dev-a", 1, 2),
        route("near", "box", 3, 4),
    ]);
    let devices = vec![sample_output("dev-a", "A"), interface("box", 4)];
    let running = group_targets(&settings, &devices, "group-a").expect("targets");

    let mut rewired = settings.clone();
    rewired.routes[1].left_channel = 1;
    rewired.routes[1].right_channel = 2;
    let (_, notice) = rebuilt(group_change(
        &rewired,
        &devices,
        "group-a",
        &running,
        Fault::None,
    ));
    assert_eq!(notice, None);

    let mut retimed = devices.clone();
    retimed[0].nominal_sample_rate = 44_100.0;
    retimed[1].nominal_sample_rate = 44_100.0;
    let (routes, _) = rebuilt(group_change(
        &settings,
        &retimed,
        "group-a",
        &running,
        Fault::None,
    ));
    assert_eq!(routes.len(), 2, "both devices moved to 44.1 kHz together");

    retimed[1].nominal_sample_rate = 48_000.0;
    assert!(matches!(
        group_change(&settings, &retimed, "group-a", &running, Fault::None),
        GroupChange::Stop(reason) if reason.contains("disagree on sample rate")
    ));

    let (routes, _) = rebuilt(group_change(
        &settings,
        &devices,
        "group-a",
        &running,
        Fault::Changed,
    ));
    assert_eq!(routes.len(), 2, "a buffer fault rebuilds the same group");

    let mut trimmed = settings.clone();
    trimmed.groups[0].destinations[0].trim_db = -12.0;
    trimmed.groups[0].destinations[1].muted = false;
    assert_eq!(
        group_change(&trimmed, &devices, "group-a", &running, Fault::None),
        GroupChange::Keep,
        "trim and mute apply live without a rebuild"
    );
}

#[test]
fn a_fault_without_a_device_event_rebuilds_once_and_stops_when_it_comes_back() {
    let settings = group_settings(vec![
        route("main", "dev-a", 1, 2),
        route("near", "box", 3, 4),
    ]);
    let devices = vec![sample_output("dev-a", "A"), interface("box", 4)];
    let running = group_targets(&settings, &devices, "group-a").expect("targets");
    // What the running engine says, and how often it was built again.
    let play = |rebuild_faults_again: bool| {
        let faulted = Cell::new(Some(true));
        let mut repaired = None;
        let mut rebuilds = 0;
        let mut stopped = None;
        let polls = Cell::new(0);
        watch_group(
            Duration::ZERO,
            || {
                polls.set(polls.get() + 1);
                // The user stops a group that plays on.
                faulted.get().filter(|_| polls.get() < 100)
            },
            || {
                let fault = Fault::of(faulted.get() == Some(true), repaired);
                match group_change(&settings, &devices, "group-a", &running, fault) {
                    GroupChange::Rebuild { .. } => {
                        rebuilds += 1;
                        repaired = Some(Instant::now());
                        faulted.set(Some(rebuild_faults_again));
                    }
                    GroupChange::Stop(reason) => {
                        stopped = Some(reason);
                        faulted.set(None);
                    }
                    GroupChange::Keep => panic!("a fault is silence"),
                }
            },
        );
        (rebuilds, stopped)
    };
    assert_eq!(play(false), (1, None), "the rebuild plays on");
    let (rebuilds, reason) = play(true);
    assert_eq!(rebuilds, 1, "no restart loop");
    let reason = reason.expect("the card says why");
    assert!(reason.ends_with("The group stopped."), "{reason}");
}

#[test]
fn group_trims_only_attenuate() {
    assert_eq!(group_trim(6.0), 0.0);
    assert_eq!(group_trim(-3.04), -3.0);
    assert_eq!(group_trim(-40.0), -24.0);
}

#[test]
fn group_state_shows_trims_at_most_unity_the_rate_now_and_the_notice() {
    let mut outputs = vec![sample_output("dev-a", "A"), sample_output("dev-b", "B")];
    for output in &mut outputs {
        output.nominal_sample_rate = 96_000.0;
    }
    let service = service_with(outputs, Vec::new());
    let mut settings = group_settings(vec![
        route("main", "dev-a", 1, 2),
        route("near", "dev-b", 1, 2),
    ]);
    settings.groups[0].notice = Some("B went away.".to_string());
    let state = build_outputs_state(
        &service,
        &mut settings,
        &crate::config::OutputsConfig::default(),
    )
    .expect("state");
    let group = &state.groups[0];
    assert!(group
        .destinations
        .iter()
        .all(|destination| destination.trim_db == 0.0));
    assert_eq!(
        group.sample_rate, 96_000.0,
        "not the rate it was saved with"
    );
    assert_eq!(group.notice.as_deref(), Some("B went away."));
    assert!(!group.playing);
}

#[test]
fn neighbor_output_wraps_in_listed_order() {
    let outputs = vec![
        ("a".to_string(), "A".to_string()),
        ("b".to_string(), "B".to_string()),
        ("c".to_string(), "C".to_string()),
    ];
    assert_eq!(
        neighbor_output(&outputs, Some("a"), 1).as_deref(),
        Some("b")
    );
    assert_eq!(
        neighbor_output(&outputs, Some("c"), 1).as_deref(),
        Some("a")
    );
    assert_eq!(
        neighbor_output(&outputs, Some("a"), -1).as_deref(),
        Some("c")
    );
    assert_eq!(
        neighbor_output(&outputs, Some("b"), -1).as_deref(),
        Some("a")
    );
    assert_eq!(
        neighbor_output(&outputs, Some("missing"), 1).as_deref(),
        Some("a")
    );
    assert_eq!(
        neighbor_output(&outputs, Some("missing"), -1).as_deref(),
        Some("c")
    );
    assert_eq!(
        neighbor_output(&outputs[..1], Some("a"), 1).as_deref(),
        Some("a")
    );
    assert_eq!(neighbor_output(&[], None, 1), None);
}
#[test]
fn activity_percent_clamps_peaks() {
    assert_eq!(activity_percent(0.0), 0);
    assert_eq!(activity_percent(-0.2), 0);
    assert_eq!(activity_percent(f32::NAN), 0);
    assert_eq!(activity_percent(0.72), 72);
    assert_eq!(activity_percent(2.0), 100);
}

#[test]
fn deleting_a_group_leaves_the_route_in_use_alone() {
    let mut settings = group_settings(vec![
        route("other", "dev-a", 1, 2),
        route("near", "dev-b", 1, 2),
    ]);
    settings.active_route_id = Some("near".to_string());
    delete_group(&mut settings, "group-a").expect("delete");
    assert!(settings.groups.is_empty());
    assert_eq!(settings.active_route_id.as_deref(), Some("near"));
    let error = delete_group(&mut settings, "group-a").expect_err("gone");
    assert_eq!(error.code, "outputs.group_not_found");
}

#[test]
fn compare_pair_stores_zero_one_or_two_routes() {
    let routes = vec![
        route("a", "dev-a", 1, 2),
        route("b", "dev-a", 3, 4),
        route("c", "dev-a", 5, 6),
    ];
    assert_eq!(
        normalize_compare_pair(Vec::new(), &routes).unwrap(),
        Vec::<String>::new()
    );
    assert_eq!(
        normalize_compare_pair(vec!["a".to_string(), "a".to_string()], &routes).unwrap(),
        vec!["a".to_string()]
    );
    assert_eq!(
        normalize_compare_pair(vec!["b".to_string(), "a".to_string()], &routes).unwrap(),
        vec!["b".to_string(), "a".to_string()]
    );
    assert_eq!(
        normalize_compare_pair(
            vec!["a".to_string(), "b".to_string(), "c".to_string()],
            &routes
        )
        .unwrap_err()
        .message,
        "Select at most two routes."
    );
    assert_eq!(
        normalize_compare_pair(vec!["gone".to_string()], &routes)
            .unwrap_err()
            .code,
        "outputs.route_not_found"
    );
}

#[test]
fn the_ab_switch_goes_to_the_other_route_and_needs_two() {
    let mut settings = DeviceSettings::default();
    let refusal = "Select exactly two routes to enable Compare.";
    for pair in [&[][..], &["a"][..]] {
        settings.compare_pair = pair.iter().map(ToString::to_string).collect();
        let error = other_of_compare_pair(&settings).unwrap_err();
        assert_eq!(
            (error.code.as_str(), error.message.as_str()),
            ("outputs.compare_pair_size", refusal)
        );
    }

    settings.compare_pair = vec!["a".to_string(), "b".to_string()];
    for (active, target) in [
        (Some("a"), "b"),
        (Some("b"), "a"),
        (Some("c"), "a"),
        (None, "a"),
    ] {
        settings.active_route_id = active.map(str::to_string);
        assert_eq!(other_of_compare_pair(&settings).unwrap(), target);
    }
}
