use super::ImportError;
use nf_profile::{MAX_CORRECTION_PREAMP_DB, MIN_CORRECTION_PREAMP_DB};

pub(crate) fn validate_preamp(preamp_db: f64, line: usize) -> Result<(), ImportError> {
    if !preamp_db.is_finite()
        || preamp_db < MIN_CORRECTION_PREAMP_DB as f64
        || preamp_db > MAX_CORRECTION_PREAMP_DB as f64
    {
        return Err(ImportError::line(
            line,
            format!(
                "preamp {preamp_db} dB is outside \
                 {MIN_CORRECTION_PREAMP_DB}..{MAX_CORRECTION_PREAMP_DB} dB"
            ),
        ));
    }
    Ok(())
}

pub(crate) fn parse_preamp(rest: &str, line: usize) -> Result<f64, ImportError> {
    let mut fields = rest.split_whitespace();
    let token = fields
        .next()
        .ok_or_else(|| ImportError::line(line, "missing preamp value"))?;
    let value = parse_finite(token, line, "preamp")?;
    if let Some(unit) = fields.next() {
        if !unit.eq_ignore_ascii_case("db") {
            return Err(ImportError::line(
                line,
                format!("unsupported preamp unit `{unit}`"),
            ));
        }
    }
    if fields.next().is_some() {
        return Err(ImportError::line(line, "unexpected preamp tokens"));
    }
    Ok(value)
}

pub(crate) fn parse_finite(token: &str, line: usize, what: &str) -> Result<f64, ImportError> {
    let value = token
        .parse::<f64>()
        .map_err(|_| ImportError::line(line, format!("`{token}` is not a {what}")))?;
    if !value.is_finite() {
        return Err(ImportError::line(
            line,
            format!("{what} must be finite (got `{token}`)"),
        ));
    }
    Ok(value)
}

pub(crate) fn rewrite_filter_aliases(line: &str) -> String {
    let mut output = String::with_capacity(line.len());
    for (index, token) in line.split_whitespace().enumerate() {
        if index > 0 {
            output.push(' ');
        }
        let replacement = if token.eq_ignore_ascii_case("LSC") {
            "LS"
        } else if token.eq_ignore_ascii_case("HSC") {
            "HS"
        } else {
            token
        };
        output.push_str(replacement);
    }
    output
}

pub(crate) fn strip_comment(line: &str) -> &str {
    match line.find('#') {
        Some(index) => &line[..index],
        None => line,
    }
}

pub(crate) fn split_fields(line: &str) -> Vec<&str> {
    let separator = if line.contains(',') {
        ','
    } else if line.contains(';') {
        ';'
    } else if line.contains('\t') {
        '\t'
    } else {
        return line
            .split_whitespace()
            .filter(|field| !field.is_empty())
            .collect();
    };
    line.split(separator)
        .map(str::trim)
        .filter(|field| !field.is_empty())
        .collect()
}

pub(crate) fn looks_like_csv_row(line: &str) -> bool {
    let has_delimiter = line.contains(',') || line.contains(';') || line.contains('\t');
    let fields = split_fields(line);
    fields.len() >= 2 && (has_delimiter || fields[0].parse::<f64>().is_ok())
}
