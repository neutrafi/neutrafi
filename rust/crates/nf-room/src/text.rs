//! Shared small text helpers for the REW and microphone-calibration parsers.

/// Split a line on commas and/or ASCII whitespace, dropping empty fields.
pub(crate) fn split_columns(line: &str) -> Vec<&str> {
    line.split(|character: char| character == ',' || character.is_ascii_whitespace())
        .filter(|field| !field.is_empty())
        .collect()
}

/// True for a comment/blank line the text formats allow.
pub(crate) fn is_ignorable(line: &str) -> bool {
    let trimmed = line.trim();
    trimmed.is_empty()
        || trimmed.starts_with('*')
        || trimmed.starts_with('#')
        || trimmed.starts_with(';')
        || trimmed.starts_with("//")
}

/// Extract the first parsable number from a free-form header value.
///
/// Handles headers such as `Sens Factor =1.2345dB, SERNO: 8100002` and
/// `Sensitivity -12.34 dBFS`. Returns `None` if no finite number is present.
pub(crate) fn first_number(text: &str) -> Option<f64> {
    let start = text
        .char_indices()
        .find(|(_, character)| {
            character.is_ascii_digit()
                || *character == '-'
                || *character == '+'
                || *character == '.'
        })
        .map(|(index, _)| index)?;
    let tail = &text[start..];
    // Try the longest prefix first so "1.2345dB" becomes 1.2345 rather than an
    // error. The loop is short because the numeric token is at the front.
    for end in (1..=tail.len()).rev() {
        if !tail.is_char_boundary(end) {
            continue;
        }
        if let Ok(value) = tail[..end].parse::<f64>() {
            if value.is_finite() {
                return Some(value);
            }
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn columns_split_on_commas_and_whitespace() {
        assert_eq!(split_columns(" 20, -1.5 ,0.0 "), vec!["20", "-1.5", "0.0"]);
        assert_eq!(split_columns("20\t-1.5"), vec!["20", "-1.5"]);
        assert!(split_columns("  , ").is_empty());
    }

    #[test]
    fn headers_yield_their_first_number() {
        assert_eq!(
            first_number("Sens Factor =1.2345dB, SERNO: 8100002"),
            Some(1.2345)
        );
        assert_eq!(first_number("Sensitivity -12.34 dBFS"), Some(-12.34));
        assert_eq!(first_number("no number here"), None);
        assert_eq!(first_number("SERNO: 8100002"), Some(8100002.0));
    }

    #[test]
    fn comments_are_ignorable() {
        assert!(is_ignorable(""));
        assert!(is_ignorable("   "));
        assert!(is_ignorable("* REW export"));
        assert!(is_ignorable("# comment"));
        assert!(!is_ignorable("20 -1.0"));
    }
}
