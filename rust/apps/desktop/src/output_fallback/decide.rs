use super::{FallbackPolicy, OutputsConfig, PriorityOutput};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OutputInfo {
    pub id: String,
    pub name: String,
    pub builtin: bool,
    pub muted: bool,
    pub mute_writable: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Action {
    Switch {
        target_id: String,
        target_name: String,
        unmute: Option<String>,
        notice: String,
    },
    Mute {
        target_id: String,
        target_name: String,
        notice: String,
    },
    Unmute {
        target_id: String,
    },
    ForgetMute {
        target_id: String,
    },
    Notice {
        message: String,
    },
}

pub struct DecisionInput<'a> {
    pub before: &'a [OutputInfo],
    pub after: &'a [OutputInfo],
    pub current_before: Option<&'a str>,
    pub current_after: Option<&'a str>,
    pub previous: Option<&'a str>,
    pub lost: Option<&'a str>,
    pub preferences: &'a OutputsConfig,
    pub survey_active: bool,
    pub user_chose_since: bool,
    pub neutrafi_muted: Option<&'a str>,
}

pub(super) fn priority_match<'a>(
    entry: &PriorityOutput,
    connected: &'a [OutputInfo],
) -> Option<&'a OutputInfo> {
    if let Some(id) = entry.id.as_deref() {
        if let Some(found) = connected.iter().find(|output| output.id == id) {
            return Some(found);
        }
    }
    let name = entry.name.to_lowercase();
    let matches: Vec<_> = connected
        .iter()
        .filter(|output| output.name.to_lowercase() == name)
        .collect();
    if matches.len() == 1 {
        Some(matches[0])
    } else {
        None
    }
}

pub(super) fn priority_first<'a>(
    priority: &[PriorityOutput],
    connected: &'a [OutputInfo],
) -> Option<&'a OutputInfo> {
    priority
        .iter()
        .find_map(|entry| priority_match(entry, connected))
}

pub(super) fn priority_rank(
    priority: &[PriorityOutput],
    connected: &[OutputInfo],
    current: &str,
) -> usize {
    priority
        .iter()
        .position(|entry| {
            priority_match(entry, connected).is_some_and(|output| output.id == current)
        })
        .unwrap_or(usize::MAX)
}

/// The one pure decision. `None` means nothing changes on the output side
/// (for example the system fallback, a returned output with return switched
/// off, a measurement, or a user's own choice).
pub fn decide(input: &DecisionInput<'_>) -> Option<Action> {
    if input.survey_active {
        return None;
    }
    let before_output = |id: &str| input.before.iter().find(|output| output.id == id);
    let after_output = |id: &str| input.after.iter().find(|output| output.id == id);
    let lost_just_now = input.lost.is_some_and(|id| {
        input.current_before == Some(id)
            && before_output(id).is_some()
            && after_output(id).is_none()
    });
    let lost_returned = input
        .lost
        .is_some_and(|id| before_output(id).is_none() && after_output(id).is_some());

    if input.user_chose_since {
        if let Some(owned) = input.neutrafi_muted {
            if let Some(output) = after_output(owned) {
                if output.muted && output.mute_writable {
                    return Some(Action::Unmute {
                        target_id: owned.to_string(),
                    });
                }
                if !output.muted {
                    return Some(Action::ForgetMute {
                        target_id: owned.to_string(),
                    });
                }
            }
            return Some(Action::ForgetMute {
                target_id: owned.to_string(),
            });
        }
        return None;
    }

    if !input.preferences.follow_system_output {
        if let Some(chosen) = input.previous {
            if let Some(output) = after_output(chosen) {
                let returned = input.lost == Some(chosen) && before_output(chosen).is_none();
                if returned {
                    if input.preferences.return_when_reappears {
                        return Some(Action::Switch {
                            target_id: chosen.to_string(),
                            target_name: output.name.clone(),
                            unmute: None,
                            notice: format!(
                                "{} is back. Now playing through {}.",
                                output.name, output.name
                            ),
                        });
                    }
                    return forget_unmuted(input);
                }
                if input.current_after != Some(chosen) {
                    return Some(Action::Switch {
                        target_id: chosen.to_string(),
                        target_name: output.name.clone(),
                        unmute: None,
                        notice: format!(
                            "The system changed the output. Now playing through {}.",
                            output.name
                        ),
                    });
                }
                return forget_unmuted(input);
            }
        }
    }

    if lost_just_now {
        let lost_id = input.lost?;
        let lost_name = before_output(lost_id)
            .map(|output| output.name.clone())
            .unwrap_or_else(|| lost_id.to_string());
        let current = input.current_after.and_then(after_output);
        let stays = |verb: &str| {
            if let Some(target) = current {
                format!(
                    "{lost_name} disconnected. No {verb} is connected; playback stays on {}.",
                    target.name
                )
            } else {
                format!("{lost_name} disconnected. No output is connected.")
            }
        };
        match input.preferences.fallback {
            FallbackPolicy::System => {
                let message = if let Some(target) = current {
                    format!(
                        "{lost_name} disconnected. Now playing through {}.",
                        target.name
                    )
                } else {
                    format!("{lost_name} disconnected. No output is connected.")
                };
                return Some(Action::Notice { message });
            }
            FallbackPolicy::Priority => {
                if let Some(target) = priority_first(&input.preferences.priority, input.after) {
                    return Some(Action::Switch {
                        target_id: target.id.clone(),
                        target_name: target.name.clone(),
                        unmute: None,
                        notice: format!(
                            "{lost_name} disconnected. Now playing through {}.",
                            target.name
                        ),
                    });
                }
                return Some(Action::Notice {
                    message: stays("priority output"),
                });
            }
            FallbackPolicy::Builtin => {
                if let Some(target) = input.after.iter().find(|output| output.builtin) {
                    return Some(Action::Switch {
                        target_id: target.id.clone(),
                        target_name: target.name.clone(),
                        unmute: None,
                        notice: format!(
                            "{lost_name} disconnected. Now playing through {}.",
                            target.name
                        ),
                    });
                }
                return Some(Action::Notice {
                    message: stays("built-in output"),
                });
            }
            FallbackPolicy::Previous => {
                if let Some(target) = input.previous.and_then(after_output) {
                    return Some(Action::Switch {
                        target_id: target.id.clone(),
                        target_name: target.name.clone(),
                        unmute: None,
                        notice: format!(
                            "{lost_name} disconnected. Now playing through {}.",
                            target.name
                        ),
                    });
                }
                return Some(Action::Notice {
                    message: stays("previous output"),
                });
            }
            FallbackPolicy::Silence => {
                let Some(target) = current else {
                    return Some(Action::Notice {
                        message: format!("{lost_name} disconnected. No output is connected."),
                    });
                };
                if target.muted {
                    return Some(Action::Notice {
                        message: format!(
                            "{lost_name} disconnected. {} is already muted.",
                            target.name
                        ),
                    });
                }
                if !target.mute_writable {
                    return Some(Action::Notice {
                        message: format!(
                            "{lost_name} disconnected. Silence cannot mute {} because it has no writable mute control.",
                            target.name
                        ),
                    });
                }
                return Some(Action::Mute {
                    target_id: target.id.clone(),
                    target_name: target.name.clone(),
                    notice: format!("{lost_name} disconnected. Muted {}.", target.name),
                });
            }
        }
    }

    if lost_returned {
        let lost_id = input.lost?;
        let output = after_output(lost_id)?;
        if input.preferences.return_when_reappears {
            let unmute = input.neutrafi_muted.and_then(|id| {
                after_output(id)
                    .filter(|owned| owned.muted)
                    .map(|_| id.to_string())
            });
            return Some(Action::Switch {
                target_id: lost_id.to_string(),
                target_name: output.name.clone(),
                unmute,
                notice: format!(
                    "{} is back. Now playing through {}.",
                    output.name, output.name
                ),
            });
        }
        return forget_unmuted(input);
    }

    if input.preferences.return_when_reappears
        && matches!(input.preferences.fallback, FallbackPolicy::Priority)
    {
        let rank = input
            .current_after
            .map(|id| priority_rank(&input.preferences.priority, input.after, id))
            .unwrap_or(usize::MAX);
        // The system jumped to a listed output that was just connected, such as
        // a monitor that woke up. Go back when the one in use ranks higher.
        let jumped_from = input.current_before.filter(|id| {
            rank != usize::MAX
                && input.current_before != input.current_after
                && after_output(id).is_some()
        });
        for (index, entry) in input.preferences.priority.iter().enumerate() {
            if index >= rank {
                break;
            }
            let Some(output) = priority_match(entry, input.after) else {
                continue;
            };
            if input.current_after == Some(output.id.as_str()) {
                continue;
            }
            if jumped_from == Some(output.id.as_str()) {
                return Some(Action::Switch {
                    target_id: output.id.clone(),
                    target_name: output.name.clone(),
                    unmute: None,
                    notice: format!("Playback stays on {}.", output.name),
                });
            }
            if before_output(&output.id).is_some() {
                continue;
            }
            return Some(Action::Switch {
                target_id: output.id.clone(),
                target_name: output.name.clone(),
                unmute: None,
                notice: format!(
                    "{} connected. Now playing through {}.",
                    output.name, output.name
                ),
            });
        }
    }

    forget_unmuted(input)
}

pub(super) fn forget_unmuted(input: &DecisionInput<'_>) -> Option<Action> {
    let owned = input.neutrafi_muted?;
    let output = input.after.iter().find(|output| output.id == owned)?;
    (!output.muted).then(|| Action::ForgetMute {
        target_id: owned.to_string(),
    })
}
