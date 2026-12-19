use super::*;

fn muted(mut output: OutputInfo, writable: bool) -> OutputInfo {
    output.muted = true;
    output.mute_writable = writable;
    output
}

#[test]
fn a_user_choice_releases_a_mute_neutrafi_owns_on_that_output() {
    let speakers = muted(output("a", "Desk Speakers"), true);
    let before = [speakers.clone(), output("b", "Desk B")];
    let preferences = prefs(FallbackPolicy::System);
    let mut case = input(&before, &before, Some("b"), Some("b"), &preferences);
    case.user_chose_since = true;
    case.neutrafi_muted = Some("a");
    assert_eq!(
        decide(&case),
        Some(Action::Unmute {
            target_id: "a".to_string()
        })
    );
}

#[test]
fn a_user_choice_forgets_the_mute_when_the_output_is_already_audible_or_unwritable() {
    let preferences = prefs(FallbackPolicy::System);
    let cases = [
        ("audible", output("a", "Desk Speakers")),
        ("unwritable", muted(output("a", "Desk Speakers"), false)),
    ];
    for (label, speakers) in cases {
        let before = [speakers, output("b", "Desk B")];
        let mut case = input(&before, &before, Some("b"), Some("b"), &preferences);
        case.user_chose_since = true;
        case.neutrafi_muted = Some("a");
        assert_eq!(
            decide(&case),
            Some(Action::ForgetMute {
                target_id: "a".to_string()
            }),
            "{label}"
        );
    }
}

#[test]
fn a_user_choice_forgets_a_mute_on_an_output_that_has_gone() {
    let before = [output("a", "Desk Speakers"), output("b", "Desk B")];
    let after = [output("b", "Desk B")];
    let preferences = prefs(FallbackPolicy::System);
    let mut case = input(&before, &after, Some("b"), Some("b"), &preferences);
    case.user_chose_since = true;
    case.neutrafi_muted = Some("a");
    assert_eq!(
        decide(&case),
        Some(Action::ForgetMute {
            target_id: "a".to_string()
        })
    );
}

#[test]
fn a_user_choice_without_an_owned_mute_changes_nothing() {
    let before = [output("a", "Desk Speakers"), output("b", "Desk B")];
    let preferences = prefs(FallbackPolicy::Priority);
    let mut case = input(&before, &before, Some("b"), Some("a"), &preferences);
    case.user_chose_since = true;
    assert_eq!(decide(&case), None);
}

#[test]
fn a_running_measurement_defers_every_decision() {
    let before = [output("a", "Desk Speakers"), output("b", "Desk B")];
    let after = [output("b", "Desk B")];
    let preferences = prefs(FallbackPolicy::Silence);
    let mut case = input(&before, &after, Some("a"), Some("b"), &preferences);
    assert!(decide(&case).is_some(), "control: the loss is acted on");
    case.survey_active = true;
    assert_eq!(decide(&case), None);
}

#[test]
fn a_returned_output_only_releases_a_mute_that_is_already_clear() {
    let before = [output("b", "Desk B")];
    let after = [output("a", "Desk Speakers"), output("b", "Desk B")];
    let mut preferences = prefs(FallbackPolicy::System);
    preferences.return_when_reappears = false;
    let mut case = input(&before, &after, Some("b"), Some("b"), &preferences);
    case.lost = Some("a");
    case.neutrafi_muted = Some("a");
    assert_eq!(
        decide(&case),
        Some(Action::ForgetMute {
            target_id: "a".to_string()
        })
    );
    let still_muted = [
        muted(output("a", "Desk Speakers"), true),
        output("b", "Desk B"),
    ];
    let mut muted_case = input(&before, &still_muted, Some("b"), Some("b"), &preferences);
    muted_case.lost = Some("a");
    muted_case.neutrafi_muted = Some("a");
    assert_eq!(decide(&muted_case), None);
}

#[test]
fn a_returned_output_is_unmuted_when_returning_is_on() {
    let before = [output("b", "Desk B")];
    let after = [
        muted(output("a", "Desk Speakers"), true),
        output("b", "Desk B"),
    ];
    let mut preferences = prefs(FallbackPolicy::System);
    preferences.return_when_reappears = true;
    let mut case = input(&before, &after, Some("b"), Some("b"), &preferences);
    case.lost = Some("a");
    case.neutrafi_muted = Some("a");
    assert_eq!(
        decide(&case),
        Some(Action::Switch {
            target_id: "a".to_string(),
            target_name: "Desk Speakers".to_string(),
            unmute: Some("a".to_string()),
            notice: "Desk Speakers is back. Now playing through Desk Speakers.".to_string(),
        })
    );
}
