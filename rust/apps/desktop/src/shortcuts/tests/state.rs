use super::super::*;
use crate::config::ShortcutsConfig;
use std::collections::BTreeMap;

fn desired(command: &str, action: Option<Action>) -> Desired {
    Desired {
        command: command.to_string(),
        action,
    }
}

#[test]
fn config_entries_keep_their_command_and_parse_only_valid_actions() {
    let mut table = BTreeMap::new();
    table.insert("Ctrl+Alt+O".to_string(), "output next".to_string());
    table.insert("Ctrl+Alt+X".to_string(), "status --json".to_string());
    table.insert("Ctrl+Alt+V".to_string(), "volume set 150".to_string());
    let map = desired_from_config(&ShortcutsConfig(table));
    assert_eq!(map["Ctrl+Alt+O"].command, "output next");
    assert_eq!(map["Ctrl+Alt+O"].action, Some(Action::OutputNext));
    assert_eq!(map["Ctrl+Alt+X"].command, "status --json");
    assert_eq!(map["Ctrl+Alt+X"].action, None);
    assert_eq!(map["Ctrl+Alt+V"].command, "volume set 150");
    assert_eq!(map["Ctrl+Alt+V"].action, None);
}

#[test]
fn statuses_follow_the_desired_keys() {
    let mut inner = Inner::default();
    inner
        .desired
        .insert("Ctrl+Alt+O".to_string(), desired("output next", None));
    inner.status.insert(
        "Ctrl+Alt+O".to_string(),
        RowStatus {
            trigger: None,
            error: Some("boom".to_string()),
        },
    );
    inner.status.insert(
        "Ctrl+Alt+Gone".to_string(),
        RowStatus {
            trigger: Some("Ctrl+Alt+Gone".to_string()),
            error: None,
        },
    );
    sync_statuses(&mut inner);
    assert_eq!(inner.status.len(), 1);
    let status = &inner.status["Ctrl+Alt+O"];
    assert_eq!(status.trigger.as_deref(), Some("Ctrl+Alt+O"));
    assert_eq!(status.error.as_deref(), Some("boom"));
}

#[test]
fn snapshot_reports_triggers_errors_and_camel_case_fields() {
    let mut inner = Inner {
        supported: true,
        reason: Some("why".to_string()),
        ..Inner::default()
    };
    inner
        .desired
        .insert("Ctrl+Alt+O".to_string(), desired("output next", None));
    inner
        .desired
        .insert("Ctrl+Alt+M".to_string(), desired("mute toggle", None));
    inner.status.insert(
        "Ctrl+Alt+O".to_string(),
        RowStatus {
            trigger: Some("Ctrl+Alt+Space".to_string()),
            error: Some("Another app already uses this combination.".to_string()),
        },
    );
    let state = inner.snapshot();
    let json = serde_json::to_value(&state).unwrap();
    assert_eq!(json["supported"], true);
    assert_eq!(json["reason"], "why");
    assert_eq!(json["shortcuts"][0]["keys"], "Ctrl+Alt+M");
    assert_eq!(json["shortcuts"][0]["trigger"], "Ctrl+Alt+M");
    assert!(json["shortcuts"][0]["error"].is_null());
    assert_eq!(json["shortcuts"][1]["trigger"], "Ctrl+Alt+Space");
    assert_eq!(
        json["shortcuts"][1]["error"],
        "Another app already uses this combination."
    );
    assert_eq!(json["shortcuts"][1]["command"], "output next");
}
