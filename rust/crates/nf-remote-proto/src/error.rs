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

pub(crate) fn validate_sha256(value: &str) -> Result<(), ProtocolError> {
    if value.len() != 64
        || !value
            .bytes()
            .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
    {
        return Err(invalid(
            "sha256",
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
    if label.is_empty() || label.len() > 8 {
        return Err(invalid("label", "must be 1..=8 characters"));
    }
    validate_finite("xM", x_m, 0.0, 1000.0)?;
    validate_finite("yM", y_m, 0.0, 1000.0)
}
