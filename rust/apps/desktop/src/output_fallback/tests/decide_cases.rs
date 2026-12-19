use super::*;

#[test]
pub(super) fn vanish_table_covers_every_policy() {
    let a = output("a", "Desk Speakers");
    let b = output("b", "Desk B");
    let c = builtin("c", "Built-in Output");
    let before = [a.clone(), b.clone(), c.clone()];
    let after_bc = [b.clone(), c.clone()];

    let mut system = prefs(FallbackPolicy::System);
    let action = decide(&input(&before, &after_bc, Some("a"), Some("b"), &system)).expect("notice");
    assert!(
        matches!(action, Action::Notice { ref message } if message.contains("Now playing through Desk B."))
    );

    system.fallback = FallbackPolicy::Priority;
    system.priority = priority(&[("Desk B", None), ("Built-in Output", Some("c"))]);
    let action =
        decide(&input(&before, &after_bc, Some("a"), Some("b"), &system)).expect("priority switch");
    assert!(matches!(action, Action::Switch { ref target_id, .. } if target_id == "b"));

    let builtin_pref = prefs(FallbackPolicy::Builtin);
    let action = decide(&input(
        &before,
        &after_bc,
        Some("a"),
        Some("b"),
        &builtin_pref,
    ))
    .expect("builtin switch");
    assert!(matches!(action, Action::Switch { ref target_id, .. } if target_id == "c"));

    let mut previous_pref = prefs(FallbackPolicy::Previous);
    let mut previous_input = input(&before, &after_bc, Some("a"), Some("c"), &previous_pref);
    previous_input.previous = Some("b");
    let action = decide(&previous_input).expect("previous switch");
    assert!(matches!(action, Action::Switch { ref target_id, .. } if target_id == "b"));

    // Previous output that vanished too leaves system choice alone.
    let after_c = [c.clone()];
    previous_pref.fallback = FallbackPolicy::Previous;
    let mut both_gone = input(&before, &after_c, Some("a"), Some("c"), &previous_pref);
    both_gone.previous = Some("b");
    both_gone.lost = Some("a");
    let action = decide(&both_gone).expect("system stays");
    assert!(!matches!(action, Action::Switch { .. }));

    let silence = prefs(FallbackPolicy::Silence);
    let action =
        decide(&input(&before, &after_bc, Some("a"), Some("b"), &silence)).expect("silence mute");
    assert!(matches!(action, Action::Mute { ref target_id, .. } if target_id == "b"));
}

#[test]
pub(super) fn none_connected_leaves_the_system_choice_and_never_switches() {
    let a = output("a", "Desk Speakers");
    let before = [a.clone()];
    let after: [OutputInfo; 0] = [];
    for fallback in [
        FallbackPolicy::System,
        FallbackPolicy::Priority,
        FallbackPolicy::Builtin,
        FallbackPolicy::Previous,
        FallbackPolicy::Silence,
    ] {
        let mut preferences = prefs(fallback);
        preferences.priority = priority(&[("Gone", Some("gone"))]);
        let action = decide(&input(&before, &after, Some("a"), None, &preferences));
        assert!(
            !matches!(
                action,
                Some(Action::Switch { .. }) | Some(Action::Mute { .. })
            ),
            "{fallback:?} must not switch or mute with no output"
        );
    }
}

#[test]
pub(super) fn priority_skips_disconnected_entries_and_two_lost_outputs() {
    let a = output("a", "Desk Speakers");
    let b = output("b", "Desk B");
    let c = output("c", "Desk C");
    let before = [a.clone(), b.clone(), c.clone()];
    let after = [c.clone()];
    let mut preferences = prefs(FallbackPolicy::Priority);
    preferences.priority = priority(&[
        ("Desk A", Some("a")),
        ("Desk B", Some("b")),
        ("Desk C", Some("c")),
    ]);
    let action =
        decide(&input(&before, &after, Some("a"), Some("c"), &preferences)).expect("switch");
    assert!(matches!(action, Action::Switch { ref target_id, .. } if target_id == "c"));
}

#[test]
pub(super) fn flicker_under_one_second_does_nothing() {
    // A vanished and returned before the stable observation: before == after.
    let a = output("a", "Desk Speakers");
    let b = output("b", "Desk B");
    let before = [a.clone(), b.clone()];
    let after = before.clone();
    let preferences = prefs(FallbackPolicy::Priority);
    assert_eq!(
        decide(&input(&before, &after, Some("a"), Some("a"), &preferences)),
        None
    );
}

#[test]
pub(super) fn return_when_reappears_on_and_off() {
    let a = output("a", "Desk Speakers");
    let b = output("b", "Desk B");
    let before = [b.clone()];
    let after = [a.clone(), b.clone()];
    let mut preferences = prefs(FallbackPolicy::Builtin);
    preferences.return_when_reappears = true;
    let mut case = input(&before, &after, Some("b"), Some("b"), &preferences);
    case.lost = Some("a");
    let action = decide(&case).expect("return switch");
    assert!(matches!(action, Action::Switch { ref target_id, .. } if target_id == "a"));

    preferences.return_when_reappears = false;
    let mut off = input(&before, &after, Some("b"), Some("b"), &preferences);
    off.lost = Some("a");
    assert_eq!(
        decide(&off),
        None,
        "appearing output changes nothing when off"
    );

    preferences.fallback = FallbackPolicy::Priority;
    preferences.priority = priority(&[("Desk Speakers", Some("a"))]);
    preferences.return_when_reappears = true;
    let mut on = input(&before, &after, Some("b"), Some("b"), &preferences);
    on.lost = Some("a");
    let action = decide(&on).expect("return on priority");
    assert!(matches!(action, Action::Switch { ref target_id, .. } if target_id == "a"));
}

#[test]
pub(super) fn user_choice_ends_a_pending_return_and_releases_silence() {
    let a = output("a", "Desk Speakers");
    let b = output("b", "Desk B");
    let c = output("c", "Desk C");
    let before = [b.clone(), c.clone()];
    let after = [a.clone(), b.clone(), c.clone()];
    let mut preferences = prefs(FallbackPolicy::Builtin);
    preferences.return_when_reappears = true;
    let mut case = input(&before, &after, Some("c"), Some("c"), &preferences);
    case.lost = Some("a");
    case.user_chose_since = true;
    assert_eq!(decide(&case), None);

    let mut mutable_b = b.clone();
    mutable_b.muted = true;
    let after_with_mute = [a.clone(), mutable_b, c.clone()];
    let mut case = input(
        &before,
        &after_with_mute,
        Some("c"),
        Some("c"),
        &preferences,
    );
    case.lost = Some("a");
    case.user_chose_since = true;
    case.neutrafi_muted = Some("b");
    let action = decide(&case).expect("unmute");
    assert_eq!(
        action,
        Action::Unmute {
            target_id: "b".to_string()
        }
    );
}

#[test]
pub(super) fn survey_active_defers_every_change() {
    let a = output("a", "Desk Speakers");
    let before = [a.clone()];
    let after = [output("b", "Desk B")];
    let mut preferences = prefs(FallbackPolicy::Priority);
    preferences.priority = priority(&[("Desk B", None)]);
    let mut case = input(&before, &after, Some("a"), Some("b"), &preferences);
    case.survey_active = true;
    assert_eq!(decide(&case), None);
    let silence = prefs(FallbackPolicy::Silence);
    let mut muted = input(&before, &after, Some("a"), Some("b"), &silence);
    muted.survey_active = true;
    assert_eq!(decide(&muted), None);
}

#[test]
pub(super) fn name_match_uses_id_first_then_unique_exact_name_case_insensitive() {
    let a = output("id-a", "Desk Speakers");
    let duplicate1 = output("dup-1", "Studio");
    let duplicate2 = output("dup-2", "Studio");
    let after = [duplicate1.clone(), duplicate2.clone(), a.clone()];
    let before = [output("lost", "Lost")];

    let mut preferences = prefs(FallbackPolicy::Priority);
    // Without id, exact name works case-insensitively.
    preferences.priority = priority(&[("desk speakers", None)]);
    let mut matching = input(&before, &after, Some("lost"), Some("dup-1"), &preferences);
    matching.lost = Some("lost");
    let action = decide(&matching).expect("name match");
    assert!(matches!(action, Action::Switch { ref target_id, .. } if target_id == "id-a"));

    // Duplicate names are ambiguous without an id.
    preferences.priority = priority(&[("Studio", None)]);
    let mut duplicate = input(&before, &after, Some("lost"), Some("dup-1"), &preferences);
    duplicate.lost = Some("lost");
    assert!(!matches!(decide(&duplicate), Some(Action::Switch { .. })));

    // Id wins even when another output has the same name.
    preferences.priority = priority(&[("Studio", Some("dup-2"))]);
    let mut by_id = input(&before, &after, Some("lost"), Some("dup-1"), &preferences);
    by_id.lost = Some("lost");
    let action = decide(&by_id).expect("id match");
    assert!(matches!(action, Action::Switch { ref target_id, .. } if target_id == "dup-2"));

    // A stale id falls back to a unique exact name.
    preferences.priority = priority(&[("Desk Speakers", Some("stale"))]);
    let mut stale = input(&before, &after, Some("lost"), Some("dup-1"), &preferences);
    stale.lost = Some("lost");
    let action = decide(&stale).expect("name fallback");
    assert!(matches!(action, Action::Switch { ref target_id, .. } if target_id == "id-a"));
}

#[test]
pub(super) fn priority_higher_new_output_switches_only_when_return_is_on() {
    let a = output("a", "Desk A");
    let b = output("b", "Desk B");
    let before = [a.clone()];
    let after = [a.clone(), b.clone()];
    let mut preferences = prefs(FallbackPolicy::Priority);
    preferences.priority = priority(&[("Desk B", None), ("Desk A", None)]);
    preferences.return_when_reappears = true;
    let action =
        decide(&input(&before, &after, Some("a"), Some("a"), &preferences)).expect("promote");
    assert!(matches!(action, Action::Switch { ref target_id, .. } if target_id == "b"));

    // A lower output appearing does not move.
    let low = output("low", "Desk Low");
    let after_low = [a.clone(), b.clone(), low.clone()];
    preferences.priority = priority(&[("Desk A", None), ("Desk Low", None)]);
    assert_eq!(
        decide(&input(
            &before,
            &after_low,
            Some("a"),
            Some("a"),
            &preferences
        )),
        None
    );

    // Current not listed: listed newly connected stands higher.
    preferences.priority = priority(&[("Desk B", None)]);
    let action = decide(&input(&before, &after, Some("a"), Some("a"), &preferences))
        .expect("unlisted current");
    assert!(matches!(action, Action::Switch { ref target_id, .. } if target_id == "b"));

    preferences.return_when_reappears = false;
    assert_eq!(
        decide(&input(&before, &after, Some("a"), Some("a"), &preferences)),
        None
    );
}

#[test]
pub(super) fn silence_mute_rules() {
    let a = output("a", "Desk Speakers");
    let before = [a.clone()];

    // Writable, unmuted output: mute and remember ownership.
    let mut b = output("b", "Desk B");
    let after = [b.clone()];
    let preferences = prefs(FallbackPolicy::Silence);
    let action = decide(&input(&before, &after, Some("a"), Some("b"), &preferences)).expect("mute");
    assert!(matches!(action, Action::Mute { ref target_id, .. } if target_id == "b"));

    // Already muted: never claim ownership or unmute it later.
    b.muted = true;
    let after_muted = [b.clone()];
    let action = decide(&input(
        &before,
        &after_muted,
        Some("a"),
        Some("b"),
        &preferences,
    ))
    .expect("notice");
    assert!(matches!(action, Action::Notice { .. }));

    // No writable mute: notice only, no Mute action.
    b.muted = false;
    b.mute_writable = false;
    let after_locked = [b.clone()];
    let action = decide(&input(
        &before,
        &after_locked,
        Some("a"),
        Some("b"),
        &preferences,
    ))
    .expect("notice");
    assert!(
        matches!(action, Action::Notice { ref message } if message.contains("no writable mute"))
    );

    // User unmuted Neutrafi's mute themselves: forget it.
    let mut owned = output("b", "Desk B");
    owned.muted = false;
    let before_owned = [owned.clone(), output("c", "Desk C")];
    let after_owned = [owned, output("c", "Desk C")];
    let mut case = input(
        &before_owned,
        &after_owned,
        Some("c"),
        Some("c"),
        &preferences,
    );
    case.neutrafi_muted = Some("b");
    let action = decide(&case).expect("forget");
    assert_eq!(
        action,
        Action::ForgetMute {
            target_id: "b".to_string()
        }
    );

    // Lost output returns with return on: switch back and unmute fallback.
    let lost = output("a", "Desk Speakers");
    let mut fallback_muted = output("b", "Desk B");
    fallback_muted.muted = true;
    let before_return = [fallback_muted];
    let after_return = [lost, before_return[0].clone()];
    let mut preferences = prefs(FallbackPolicy::Silence);
    preferences.return_when_reappears = true;
    let mut case = input(
        &before_return,
        &after_return,
        Some("b"),
        Some("b"),
        &preferences,
    );
    case.lost = Some("a");
    case.neutrafi_muted = Some("b");
    let action = decide(&case).expect("switch and unmute");
    assert!(matches!(
        action,
        Action::Switch { ref target_id, ref unmute, .. }
            if target_id == "a" && unmute.as_deref() == Some("b")
    ));

    // Already muted fallback is never unmuted when the lost output returns.
    case.neutrafi_muted = None;
    let action = decide(&case).expect("switch without unmute");
    assert!(matches!(
        action,
        Action::Switch { ref target_id, ref unmute, .. }
            if target_id == "a" && unmute.is_none()
    ));
}

#[test]
pub(super) fn priority_table_and_ambiguous_names_are_deterministic() {
    type Case = (
        Vec<(&'static str, Option<&'static str>)>,
        &'static str,
        &'static str,
    );
    let mut table: Vec<Case> = vec![
        (vec![("Desk B", Some("b")), ("Desk C", None)], "b", "Desk B"),
        (vec![("desk c", None)], "c", "Desk C"),
        (vec![("Missing", None), ("Desk C", None)], "c", "Desk C"),
    ];
    let b = output("b", "Desk B");
    let c = output("c", "Desk C");
    let before = [output("a", "Desk A")];
    let after = [b, c];
    let mut preferences = prefs(FallbackPolicy::Priority);
    for (entries, expected_id, expected_name) in table.drain(..) {
        preferences.priority = priority(&entries);
        let action =
            decide(&input(&before, &after, Some("a"), Some("b"), &preferences)).expect("switch");
        match action {
            Action::Switch {
                target_id,
                target_name,
                ..
            } => {
                assert_eq!(target_id, expected_id);
                assert_eq!(target_name, expected_name);
            }
            other => panic!("expected switch, got {other:?}"),
        }
    }
}
