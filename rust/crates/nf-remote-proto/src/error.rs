/// Parse/serialization or contract violation.
#[derive(Debug, thiserror::Error)]
pub enum ProtocolError {
    /// The JSON did not match the v1 envelope or payload shape.
    #[error("invalid NFRP JSON: {0}")]
    Json(#[from] serde_json::Error),
    /// `protocol` was not `neutrafi.remote`.
    #[error("unsupported protocol name: {0}")]
    InvalidProtocol(String),
    /// A different wire major was presented.
    #[error("unsupported protocol version: {0}")]
    UnsupportedVersion(u32),
    /// A field violated the v1 contract.
    #[error("invalid NFRP field: {0}")]
    Invalid(String),
}

pub(crate) fn invalid(field: &str, reason: &str) -> ProtocolError {
    ProtocolError::Invalid(format!("{field} {reason}"))
}

/// Check a text field's length in characters, as `schema.json` counts it.
pub(crate) fn validate_text(field: &str, text: &str, max: usize) -> Result<(), ProtocolError> {
    if text.is_empty() || text.chars().count() > max {
        return Err(invalid(field, &format!("must be 1..={max} characters")));
    }
    Ok(())
}

/// Check a 1-based survey position: at most 64 points, index within the count.
pub(crate) fn validate_progress(index: u32, count: u32) -> Result<(), ProtocolError> {
    if !(1..=64).contains(&count) {
        return Err(invalid("pointCount", "must be 1..=64"));
    }
    if !(1..=count).contains(&index) {
        return Err(invalid("pointIndex", "must be within 1..=pointCount"));
    }
    Ok(())
}

pub(crate) fn validate_message_id(id: &str) -> Result<(), ProtocolError> {
    if id.is_empty() || id.len() > 64 {
        return Err(invalid("id", "must be 1..=64 characters"));
    }
    if !id
        .bytes()
        .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'.' | b':' | b'-'))
    {
        return Err(invalid("id", "must use A-Z, a-z, 0-9, _ . : -"));
    }
    Ok(())
}

pub(crate) fn validate_token(field: &str, token: &str) -> Result<(), ProtocolError> {
    if !(16..=512).contains(&token.len()) {
        return Err(invalid(field, "must be 16..=512 characters"));
    }
    if !token
        .bytes()
        .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-'))
    {
        return Err(invalid(field, "must be base64url without padding"));
    }
    Ok(())
}

/// 32 bytes as lowercase hexadecimal: a SHA-256 or a pairing nonce.
pub(crate) fn validate_hex_32(field: &str, value: &str) -> Result<(), ProtocolError> {
    if value.len() != 64
        || !value
            .bytes()
            .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
    {
        return Err(invalid(
            field,
            "must be 64 lowercase hexadecimal characters",
        ));
    }
    Ok(())
}

pub(crate) fn validate_finite(
    field: &str,
    value: f64,
    min: f64,
    max: f64,
) -> Result<(), ProtocolError> {
    if !value.is_finite() || !(min..=max).contains(&value) {
        return Err(invalid(
            field,
            &format!("must be a finite number in {min}..={max}"),
        ));
    }
    Ok(())
}

pub(crate) fn validate_point(
    id: &str,
    label: &str,
    x_m: f64,
    y_m: f64,
) -> Result<(), ProtocolError> {
    validate_message_id(id)?;
    validate_text("label", label, 8)?;
    validate_finite("xM", x_m, 0.0, 1000.0)?;
    validate_finite("yM", y_m, 0.0, 1000.0)
}
