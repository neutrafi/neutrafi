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
                "preamp {} dB is outside {MIN_CORRECTION_PREAMP_DB}..{MAX_CORRECTION_PREAMP_DB} dB",
                nf_apo::format_number(preamp_db as f32)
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

pub(crate) fn strip_comment(line: &str) -> &str {
    match line.find('#') {
        Some(index) => &line[..index],
        None => line,
    }
}

/// The columns of a table row, parted by commas, semicolons, tabs or spaces.
/// Where something else parts the columns, a comma between two digits is a
/// decimal comma: `20;1,5` is 20 and 1.5.
pub(crate) fn split_fields(line: &str) -> Vec<String> {
    let columns = |separator: Option<char>| -> Vec<&str> {
        let fields: Vec<&str> = match separator {
            Some(separator) => line.split(separator).collect(),
            None => line.split_whitespace().collect(),
        };
        fields
            .into_iter()
            .map(str::trim)
            .filter(|field| !field.is_empty())
            .collect()
    };
    let other = [';', '\t'].into_iter().find(|&mark| line.contains(mark));
    let fields = columns(other);
    if fields.len() > 1 && !line.contains('.') && fields.iter().any(|f| has_decimal_comma(f)) {
        return fields.iter().map(|field| field.replace(',', ".")).collect();
    }
    let separator = if line.contains(',') { Some(',') } else { other };
    columns(separator).into_iter().map(String::from).collect()
}

fn has_decimal_comma(field: &str) -> bool {
    let is_digit = |character: char| character.is_ascii_digit();
    field
        .split_once(',')
        .is_some_and(|(whole, part)| whole.ends_with(is_digit) && part.starts_with(is_digit))
}

pub(crate) fn looks_like_csv_row(line: &str) -> bool {
    let has_delimiter = line.contains(',') || line.contains(';') || line.contains('\t');
    let fields = split_fields(line);
    fields.len() >= 2 && (has_delimiter || fields[0].parse::<f64>().is_ok())
}
