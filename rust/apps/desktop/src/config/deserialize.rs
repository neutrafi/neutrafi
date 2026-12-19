use super::{de, Deserialize, Deserializer, CONFIG_VERSION};

pub(super) fn de_percent<'de, D: Deserializer<'de>>(d: D) -> Result<u8, D::Error> {
    let value = i64::deserialize(d)?;
    if (0..=100).contains(&value) {
        Ok(value as u8)
    } else {
        Err(de::Error::custom("must be between 0 and 100"))
    }
}

pub(super) fn de_reminder_months<'de, D: Deserializer<'de>>(d: D) -> Result<u8, D::Error> {
    let value = i64::deserialize(d)?;
    if matches!(value, 0 | 1 | 3 | 6) {
        Ok(value as u8)
    } else {
        Err(de::Error::custom("must be 0 (off), 1, 3 or 6"))
    }
}

pub(super) fn normalize_accent(value: &str) -> Option<String> {
    let hex = value.trim().strip_prefix('#')?;
    if !hex.chars().all(|c| c.is_ascii_hexdigit()) {
        return None;
    }
    let expanded = match hex.len() {
        3 => hex.chars().flat_map(|c| [c, c]).collect::<String>(),
        6 => hex.to_string(),
        _ => return None,
    };
    Some(format!("#{}", expanded.to_ascii_uppercase()))
}

pub(super) fn de_accent<'de, D: Deserializer<'de>>(d: D) -> Result<String, D::Error> {
    normalize_accent(&String::deserialize(d)?)
        .ok_or_else(|| de::Error::custom("must be a hex colour like #111111"))
}

pub(super) fn de_non_empty<'de, D: Deserializer<'de>>(d: D) -> Result<String, D::Error> {
    let value = String::deserialize(d)?;
    if value.trim().is_empty() {
        Err(de::Error::custom("must not be empty"))
    } else {
        Ok(value)
    }
}

/// One shared identifier check for config, commands and backend input.
pub(crate) fn validate_app_identifier(value: &str) -> Result<(), String> {
    let length = value.chars().count();
    let valid = (1..=256).contains(&length)
        && value.trim() == value
        && !value.chars().any(char::is_control);
    if valid {
        Ok(())
    } else {
        Err(
            "must be 1 to 256 characters with no control characters or leading or trailing space"
                .to_string(),
        )
    }
}

pub(super) fn de_identifier<'de, D: Deserializer<'de>>(d: D) -> Result<String, D::Error> {
    let value = String::deserialize(d)?;
    validate_app_identifier(&value).map_err(de::Error::custom)?;
    Ok(value)
}

pub(super) fn de_talk_apps<'de, D: Deserializer<'de>>(d: D) -> Result<Vec<String>, D::Error> {
    let values = Vec::<String>::deserialize(d)?;
    if values.iter().any(|value| value.trim().is_empty()) {
        Err(de::Error::custom("entries must not be empty"))
    } else {
        Ok(values)
    }
}

pub(super) fn de_version<'de, D: Deserializer<'de>>(d: D) -> Result<u32, D::Error> {
    let value = u32::deserialize(d)?;
    if value == CONFIG_VERSION {
        Ok(value)
    } else {
        Err(de::Error::custom(format!(
            "must be {CONFIG_VERSION}; this build does not read version {value}"
        )))
    }
}

pub(super) fn de_optional_id<'de, D: Deserializer<'de>>(d: D) -> Result<Option<String>, D::Error> {
    match Option::<String>::deserialize(d)? {
        Some(value) if value.trim().is_empty() => Err(de::Error::custom("must not be empty")),
        other => Ok(other),
    }
}
