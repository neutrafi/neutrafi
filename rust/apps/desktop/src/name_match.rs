//! Resolve a user-supplied name or id against a list of `(id, name)` items.
//!
//! Exact id wins first, then a case-insensitive exact name, then a unique
//! case-insensitive part of a name. Duplicate matches are an error that names
//! every candidate.

use std::fmt;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MatchError {
    NotFound {
        target: String,
    },
    Ambiguous {
        target: String,
        matches: Vec<(String, String)>,
    },
}

impl fmt::Display for MatchError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NotFound { target } => write!(formatter, "nothing matches `{target}`"),
            Self::Ambiguous { target, matches } => {
                write!(formatter, "`{target}` is ambiguous; matches: ")?;
                for (index, (id, name)) in matches.iter().enumerate() {
                    if index > 0 {
                        formatter.write_str(", ")?;
                    }
                    write!(formatter, "{name} ({id})")?;
                }
                Ok(())
            }
        }
    }
}

impl std::error::Error for MatchError {}

impl MatchError {
    pub fn into_command_error(self) -> crate::CommandError {
        let code = match self {
            Self::NotFound { .. } => "name.not_found",
            Self::Ambiguous { .. } => "name.ambiguous",
        };
        crate::CommandError::new(code, self.to_string())
    }
}

fn ambiguous(target: &str, matches: &[&(String, String)]) -> MatchError {
    MatchError::Ambiguous {
        target: target.to_string(),
        matches: matches
            .iter()
            .map(|(id, name)| (id.clone(), name.clone()))
            .collect(),
    }
}

/// Resolve `target` against items ordered as the caller lists them.
pub fn resolve_name(target: &str, items: &[(String, String)]) -> Result<String, MatchError> {
    if target.is_empty() {
        return Err(MatchError::NotFound {
            target: target.to_string(),
        });
    }
    let exact_ids: Vec<_> = items.iter().filter(|(id, _)| id == target).collect();
    if exact_ids.len() == 1 {
        return Ok(exact_ids[0].0.clone());
    }
    if exact_ids.len() > 1 {
        return Err(ambiguous(target, &exact_ids));
    }

    let lower = target.to_lowercase();
    let exact_names: Vec<_> = items
        .iter()
        .filter(|(_, name)| name.to_lowercase() == lower)
        .collect();
    if exact_names.len() == 1 {
        return Ok(exact_names[0].0.clone());
    }
    if exact_names.len() > 1 {
        return Err(ambiguous(target, &exact_names));
    }

    let partial: Vec<_> = items
        .iter()
        .filter(|(_, name)| name.to_lowercase().contains(&lower))
        .collect();
    match partial.len() {
        0 => Err(MatchError::NotFound {
            target: target.to_string(),
        }),
        1 => Ok(partial[0].0.clone()),
        _ => Err(ambiguous(target, &partial)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn items() -> Vec<(String, String)> {
        vec![
            ("usb-dac".to_string(), "Studio DAC".to_string()),
            ("builtin".to_string(), "Studio DAC".to_string()),
            ("hdmi".to_string(), "Desk Speakers".to_string()),
            (
                "studio-monitor".to_string(),
                "Nearfield Monitors".to_string(),
            ),
        ]
    }

    #[test]
    fn exact_id_wins_before_a_name() {
        assert_eq!(resolve_name("usb-dac", &items()).unwrap(), "usb-dac");
    }

    #[test]
    fn exact_name_is_case_insensitive() {
        // Two items share the exact name, so the name itself is ambiguous.
        let error = resolve_name("studio dac", &items()).unwrap_err();
        assert!(matches!(error, MatchError::Ambiguous { .. }));
        let mut unique = items();
        unique[2].1 = "Desk Speakers".to_string();
        unique[1].1 = "Built-in Output".to_string();
        assert_eq!(resolve_name("studio dac", &unique).unwrap(), "usb-dac");
    }

    #[test]
    fn unique_part_of_a_name_resolves() {
        assert_eq!(resolve_name("desk", &items()).unwrap(), "hdmi");
        assert_eq!(
            resolve_name("NEARFIELD", &items()).unwrap(),
            "studio-monitor"
        );
    }

    #[test]
    fn ambiguous_part_lists_every_match() {
        let error = resolve_name("studio", &items()).unwrap_err();
        let message = error.to_string();
        assert_eq!(
            message,
            "`studio` is ambiguous; matches: Studio DAC (usb-dac), Studio DAC (builtin)"
        );
    }

    #[test]
    fn missing_and_empty_names_are_not_found() {
        assert!(matches!(
            resolve_name("nope", &items()),
            Err(MatchError::NotFound { .. })
        ));
        assert!(matches!(
            resolve_name("", &items()),
            Err(MatchError::NotFound { .. })
        ));
    }
}
