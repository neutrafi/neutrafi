//! Equalizer APO-compatible configuration parser for Neutrafi.
//!
//! This is deliberately the IIR/GraphicEQ subset the global EQ engine can
//! represent. Unsupported Equalizer APO features (Convolution, VST, Include,
//! Device, Stage, If/Else, custom IIR, Modal, LSC/HSC, slope shelves) are
//! rejected with a line number rather than silently misinterpreted.

use nf_eq::{
    Channel, EqError, FilterKind, GlobalEq, ParametricBand, GRAPHIC_BAND_COUNT,
    GRAPHIC_FREQUENCIES_HZ, MAX_GRAPHIC_GAIN_DB, MAX_PARAMETRIC_BANDS, MAX_PARAMETRIC_GAIN_DB,
    MAX_PREAMP_DB, MIN_PREAMP_DB,
};
use std::fmt::Write as _;

#[derive(Debug, thiserror::Error)]
pub enum ApoError {
    #[error("line {line}: {message}")]
    Line { line: usize, message: String },
    #[error("invalid EQ: {0}")]
    InvalidEq(#[from] EqError),
}

impl ApoError {
    fn line(line: usize, message: impl Into<String>) -> Self {
        Self::Line {
            line,
            message: message.into(),
        }
    }
}

/// Parse an Equalizer APO configuration into the product's global EQ model.
pub fn parse(input: &str) -> Result<GlobalEq, ApoError> {
    let mut eq = GlobalEq::default();
    eq.graphic.bands_db = vec![0.0; GRAPHIC_BAND_COUNT];
    eq.parametric.bands.clear();
    eq.preamp_db = 0.0;
    eq.enabled = true;

    let mut current_channel = Channel::Both;

    for (line_index, raw_line) in input.lines().enumerate() {
        let line_number = line_index + 1;
        let line = strip_comment(raw_line).trim();
        if line.is_empty() {
            continue;
        }
        let (command, rest) = match line.split_once(':') {
            Some((command, rest)) => (command.trim(), rest.trim()),
            None => {
                return Err(ApoError::line(
                    line_number,
                    "expected `Command: parameters`",
                ))
            }
        };

        let normalized = command.to_ascii_lowercase();
        if normalized == "preamp" {
            let value = parse_leading_number(rest).map_err(|message| {
                ApoError::line(line_number, format!("invalid Preamp: {message}"))
            })?;
            eq.preamp_db = (eq.preamp_db + value).clamp(MIN_PREAMP_DB, MAX_PREAMP_DB);
        } else if normalized == "graphiceq" {
            let bands = parse_graphic_eq(rest, line_number)?;
            eq.graphic.bands_db = bands;
        } else if normalized == "channel" {
            current_channel = parse_channel(rest, line_number)?;
        } else if normalized == "filter" || normalized.starts_with("filter ") {
            let band = parse_filter(rest, current_channel, line_number)?;
            if eq.parametric.bands.len() >= MAX_PARAMETRIC_BANDS {
                return Err(ApoError::line(
                    line_number,
                    format!("too many parametric bands; maximum is {MAX_PARAMETRIC_BANDS}"),
                ));
            }
            eq.parametric.bands.push(band);
        } else {
            return Err(ApoError::line(
                line_number,
                format!("unsupported Equalizer APO command `{command}`"),
            ));
        }
    }

    eq.validate()?;
    Ok(eq)
}

/// Export the supported subset in a stable, readable Equalizer APO format.
pub fn export(eq: &GlobalEq) -> String {
    let mut output = String::new();
    if eq.preamp_db.abs() > 0.0001 {
        let _ = writeln!(output, "Preamp: {} dB", format_number(eq.preamp_db));
    }

    if eq.graphic.enabled && eq.graphic.bands_db.iter().any(|gain| gain.abs() > 0.0001) {
        output.push_str("GraphicEQ: ");
        for (index, frequency) in GRAPHIC_FREQUENCIES_HZ.iter().enumerate() {
            if index > 0 {
                output.push_str("; ");
            }
            let gain = eq.graphic.bands_db.get(index).copied().unwrap_or(0.0);
            let _ = write!(
                output,
                "{} {}",
                format_number(*frequency),
                format_number(gain)
            );
        }
        output.push('\n');
    }

    if eq.parametric.enabled {
        let mut current_channel = Channel::Both;
        for band in &eq.parametric.bands {
            if band.channel != current_channel {
                let label = match band.channel {
                    Channel::Both => "Both",
                    Channel::Left => "L",
                    Channel::Right => "R",
                };
                let _ = writeln!(output, "Channel: {label}");
                current_channel = band.channel;
            }
            let state = if band.enabled { "ON" } else { "OFF" };
            let _ = write!(
                output,
                "Filter: {} {} Fc {} Hz",
                state,
                band.kind.apo_code(),
                format_number(band.frequency_hz)
            );
            if band.kind.uses_gain() {
                let _ = write!(output, " Gain {} dB", format_number(band.gain_db));
            }
            let _ = writeln!(output, " Q {}", format_number(band.q));
        }
    }

    if output.is_empty() {
        output.push_str("# Flat / no active EQ\n");
    }
    output
}

fn strip_comment(line: &str) -> &str {
    match line.find('#') {
        Some(index) => &line[..index],
        None => line,
    }
}

fn parse_filter(
    rest: &str,
    channel: Channel,
    line_number: usize,
) -> Result<ParametricBand, ApoError> {
    let tokens: Vec<&str> = rest.split_whitespace().collect();
    if tokens.len() < 2 {
        return Err(ApoError::line(
            line_number,
            "Filter requires ON/OFF and a filter type",
        ));
    }
    let enabled = match tokens[0].to_ascii_lowercase().as_str() {
        "on" => true,
        "off" => false,
        other => {
            return Err(ApoError::line(
                line_number,
                format!("expected ON or OFF, got `{other}`"),
            ))
        }
    };
    let kind_token = tokens[1];
    let kind = match kind_token.to_ascii_uppercase().as_str() {
        "PK" | "PEQ" => FilterKind::Peaking,
        "LS" => FilterKind::LowShelf,
        "HS" => FilterKind::HighShelf,
        "LP" | "LPQ" => FilterKind::LowPass,
        "HP" | "HPQ" => FilterKind::HighPass,
        "NO" | "NOTCH" => FilterKind::Notch,
        "BP" | "BPQ" => FilterKind::BandPass,
        "AP" | "APQ" => FilterKind::AllPass,
        "MODAL" | "IIR" | "LSC" | "HSC" => {
            return Err(ApoError::line(
                line_number,
                format!("filter type `{kind_token}` is not supported in this build"),
            ))
        }
        other => {
            return Err(ApoError::line(
                line_number,
                format!("unknown filter type `{other}`"),
            ))
        }
    };

    let mut frequency_hz: Option<f32> = None;
    let mut gain_db: Option<f32> = None;
    let mut q: Option<f32> = None;
    let mut bandwidth_oct: Option<f32> = None;
    let mut index = 2;
    while index < tokens.len() {
        let key = tokens[index].to_ascii_lowercase();
        match key.as_str() {
            "fc" => {
                let (value, used) = parse_value_with_units(&tokens[index + 1..], line_number)?;
                frequency_hz = Some(value);
                index += 1 + used;
            }
            "gain" => {
                let (value, used) = parse_value_with_units(&tokens[index + 1..], line_number)?;
                gain_db = Some(value);
                index += 1 + used;
            }
            "q" => {
                let (value, used) = parse_value_with_units(&tokens[index + 1..], line_number)?;
                q = Some(value);
                index += 1 + used;
            }
            "bw" => {
                // `BW Oct 0.167`; accept `BW 0.167` too.
                let mut offset = index + 1;
                if tokens
                    .get(offset)
                    .is_some_and(|token| token.eq_ignore_ascii_case("oct"))
                {
                    offset += 1;
                }
                let (value, used) = parse_value_with_units(&tokens[offset..], line_number)?;
                bandwidth_oct = Some(value);
                index = offset + used;
            }
            _ => {
                return Err(ApoError::line(
                    line_number,
                    format!("unexpected filter parameter `{}`", tokens[index]),
                ))
            }
        }
    }

    let frequency_hz = frequency_hz
        .ok_or_else(|| ApoError::line(line_number, "filter is missing `Fc <frequency>`"))?;
    let gain_db = gain_db.unwrap_or(0.0);
    if kind.uses_gain() && gain_db.abs() > MAX_PARAMETRIC_GAIN_DB {
        return Err(ApoError::line(
            line_number,
            format!("gain must be within ±{MAX_PARAMETRIC_GAIN_DB} dB"),
        ));
    }
    let q = match (q, bandwidth_oct) {
        (Some(q), _) => q,
        (None, Some(bw)) => {
            if bw <= 0.0 {
                return Err(ApoError::line(line_number, "BW must be positive"));
            }
            let q = 1.0 / (2.0 * ((std::f32::consts::LN_2 / 2.0) * bw).sinh());
            if !q.is_finite() || q <= 0.0 {
                return Err(ApoError::line(line_number, "BW produced an invalid Q"));
            }
            q
        }
        (None, None) => match kind {
            FilterKind::Peaking | FilterKind::BandPass | FilterKind::AllPass => 1.0,
            FilterKind::LowShelf
            | FilterKind::HighShelf
            | FilterKind::LowPass
            | FilterKind::HighPass
            | FilterKind::Notch => 0.707,
        },
    };

    let band = ParametricBand {
        enabled,
        kind,
        frequency_hz,
        gain_db,
        q,
        channel,
    };
    // Validate against the engine model so errors are local to this line.
    band.validate(0)
        .map_err(|error| ApoError::line(line_number, error.to_string()))?;
    Ok(band)
}

/// Read a number from `tokens`, consuming an optional unit token (`Hz`, `dB`).
/// Returns the value and how many tokens were consumed, including the value.
fn parse_value_with_units(tokens: &[&str], line_number: usize) -> Result<(f32, usize), ApoError> {
    let token = tokens
        .first()
        .ok_or_else(|| ApoError::line(line_number, "missing numeric value"))?;
    let (value, unit_inline) =
        split_number_and_unit(token).map_err(|message| ApoError::line(line_number, message))?;
    let mut consumed = 1;
    let mut unit = unit_inline;
    if unit.is_none() {
        if let Some(next) = tokens.get(1) {
            let lower = next.to_ascii_lowercase();
            if lower == "hz" || lower == "khz" || lower == "db" || lower == "oct" {
                unit = Some(lower);
                consumed = 2;
            }
        }
    }
    let lower = unit.as_deref();
    if lower == Some("khz") {
        return Ok((value * 1_000.0, consumed));
    }
    if lower == Some("hz") || lower == Some("db") || lower == Some("oct") || unit.is_none() {
        return Ok((value, consumed));
    }
    Err(ApoError::line(
        line_number,
        format!("unsupported unit `{}`", unit.unwrap_or_default()),
    ))
}

fn split_number_and_unit(token: &str) -> Result<(f32, Option<String>), String> {
    let token = token.trim();
    if token.is_empty() {
        return Err("empty numeric value".to_string());
    }
    let split_at = token
        .char_indices()
        .find(|(_, ch)| !(ch.is_ascii_digit() || *ch == '.' || *ch == '-' || *ch == '+'))
        .map(|(index, _)| index)
        .unwrap_or(token.len());
    let (number, unit) = token.split_at(split_at);
    let value = number
        .parse::<f32>()
        .map_err(|_| format!("`{number}` is not a number"))?;
    if !value.is_finite() {
        return Err("value must be finite".to_string());
    }
    let unit = unit.trim().to_ascii_lowercase();
    Ok((value, if unit.is_empty() { None } else { Some(unit) }))
}

fn parse_leading_number(rest: &str) -> Result<f32, String> {
    let token = rest.split_whitespace().next().ok_or("missing value")?;
    let (value, unit) = split_number_and_unit(token)?;
    match unit.as_deref() {
        None | Some("db") => Ok(value),
        Some(other) => Err(format!("unsupported unit `{other}`")),
    }
}

fn parse_channel(rest: &str, line_number: usize) -> Result<Channel, ApoError> {
    let tokens: Vec<&str> = rest.split_whitespace().collect();
    if tokens.is_empty() {
        return Err(ApoError::line(line_number, "Channel requires a channel"));
    }
    let mut is_left = false;
    let mut is_right = false;
    for token in tokens {
        match token.to_ascii_lowercase().as_str() {
            "l" | "left" | "1" => is_left = true,
            "r" | "right" | "2" => is_right = true,
            "both" | "all" => {
                is_left = true;
                is_right = true;
            }
            other => {
                return Err(ApoError::line(
                    line_number,
                    format!("channel `{other}` is not supported in this stereo build"),
                ))
            }
        }
    }
    match (is_left, is_right) {
        (true, true) => Ok(Channel::Both),
        (true, false) => Ok(Channel::Left),
        (false, true) => Ok(Channel::Right),
        (false, false) => Err(ApoError::line(line_number, "no channel selected")),
    }
}

fn parse_graphic_eq(rest: &str, line_number: usize) -> Result<Vec<f32>, ApoError> {
    let mut points: Vec<(f32, f32)> = Vec::new();
    for point in rest.split(';') {
        let point = point.trim();
        if point.is_empty() {
            continue;
        }
        let tokens: Vec<&str> = point.split_whitespace().collect();
        if tokens.len() < 2 {
            return Err(ApoError::line(
                line_number,
                "GraphicEQ points must be `<frequency> <gain>`",
            ));
        }
        let (frequency, used) = parse_value_with_units(&tokens, line_number)?;
        let (gain, _) = parse_value_with_units(&tokens[used..], line_number)?;
        if frequency <= 0.0 {
            return Err(ApoError::line(
                line_number,
                "GraphicEQ frequency must be positive",
            ));
        }
        if points.len() >= 64 {
            return Err(ApoError::line(
                line_number,
                "GraphicEQ supports at most 64 points",
            ));
        }
        points.push((
            frequency,
            gain.clamp(-MAX_GRAPHIC_GAIN_DB, MAX_GRAPHIC_GAIN_DB),
        ));
    }
    if points.len() < 2 {
        return Err(ApoError::line(
            line_number,
            "GraphicEQ requires at least two points",
        ));
    }
    points.sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap_or(std::cmp::Ordering::Equal));

    let mut bands = vec![0.0f32; GRAPHIC_BAND_COUNT];
    for (index, center) in GRAPHIC_FREQUENCIES_HZ.iter().enumerate() {
        let center = *center;
        if center < points[0].0 || center > points[points.len() - 1].0 {
            // Equalizer APO: flat outside the supplied point range.
            continue;
        }
        let gain = interpolate_log(&points, center);
        bands[index] = gain.clamp(-MAX_GRAPHIC_GAIN_DB, MAX_GRAPHIC_GAIN_DB);
    }
    Ok(bands)
}

fn interpolate_log(points: &[(f32, f32)], frequency: f32) -> f32 {
    if frequency <= points[0].0 {
        return points[0].1;
    }
    if frequency >= points[points.len() - 1].0 {
        return points[points.len() - 1].1;
    }
    for pair in points.windows(2) {
        let (f0, g0) = pair[0];
        let (f1, g1) = pair[1];
        if frequency >= f0 && frequency <= f1 {
            if (f1 - f0).abs() < f32::EPSILON {
                return g1;
            }
            let t = (frequency.ln() - f0.ln()) / (f1.ln() - f0.ln());
            return g0 + (g1 - g0) * t;
        }
    }
    0.0
}

fn format_number(value: f32) -> String {
    let rounded = (value * 1000.0).round() / 1000.0;
    let mut text = format!("{rounded:.3}");
    while text.contains('.') && text.ends_with('0') {
        text.pop();
    }
    if text.ends_with('.') {
        text.pop();
    }
    if text == "-0" {
        "0".to_string()
    } else {
        text
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use nf_eq::EqEngine;

    fn response(eq: &GlobalEq, frequency: f32) -> f32 {
        EqEngine::new(48_000, 2, eq.clone())
            .expect("engine")
            .response_db(frequency)
    }

    #[test]
    fn parses_all_filter_types_and_optional_index() {
        let input = r#"
            Preamp: -6.0 dB
            Filter 1: ON PK Fc 1000 Hz Gain -3.0 dB Q 1.25
            Filter 2: ON LS Fc 100 Hz Gain 3.0 dB Q 0.707
            Filter 3: ON HS Fc 10000 Hz Gain -2.0 dB Q 0.707
            Filter 4: ON LP Fc 20000 Hz Q 0.707
            Filter 5: ON HP Fc 30 Hz Q 0.707
            Filter 6: ON NO Fc 60 Hz Q 5
            Filter 7: ON BP Fc 1000 Hz Q 2
            Filter 8: ON AP Fc 1000 Hz Q 0.7
        "#;
        let eq = parse(input).expect("parse");
        assert_eq!(eq.parametric.bands.len(), 8);
        assert_eq!(eq.parametric.bands[0].kind, FilterKind::Peaking);
        assert!((response(&eq, 1000.0) - (-3.0 - 6.0 + 0.0)).abs() < 0.6);
    }

    #[test]
    fn aliases_peq_lpq_hpq() {
        let eq = parse(
            "Filter: ON PEQ Fc 1000 Hz Gain 2 dB Q 1\n\
             Filter: ON LPQ Fc 5000 Hz Q 0.707\n\
             Filter: ON HPQ Fc 50 Hz Q 0.707\n",
        )
        .expect("parse");
        assert_eq!(eq.parametric.bands[0].kind, FilterKind::Peaking);
        assert_eq!(eq.parametric.bands[1].kind, FilterKind::LowPass);
        assert_eq!(eq.parametric.bands[2].kind, FilterKind::HighPass);
    }

    #[test]
    fn channel_applies_to_following_filters() {
        let eq = parse(
            "Channel: L\n\
             Filter: ON PK Fc 1000 Hz Gain 3 dB Q 1\n\
             Channel: R\n\
             Filter: ON PK Fc 2000 Hz Gain -2 dB Q 1\n",
        )
        .expect("parse");
        assert_eq!(eq.parametric.bands[0].channel, Channel::Left);
        assert_eq!(eq.parametric.bands[1].channel, Channel::Right);
    }

    #[test]
    fn channel_numeric_and_all_forms() {
        assert_eq!(parse_channel("1", 1).unwrap(), Channel::Left);
        assert_eq!(parse_channel("2", 1).unwrap(), Channel::Right);
        assert_eq!(parse_channel("L R", 1).unwrap(), Channel::Both);
        assert_eq!(parse_channel("all", 1).unwrap(), Channel::Both);
        assert!(parse_channel("C", 1).is_err());
    }

    #[test]
    fn graphic_eq_interpolates_log_frequency_and_is_flat_outside() {
        let eq = parse("GraphicEQ: 100 0; 1000 6; 10000 0").expect("parse");
        // 250 and 500 are between 100 and 1000; log interpolation is positive.
        assert!(eq.graphic.bands_db[3] > 0.0);
        assert!(eq.graphic.bands_db[4] > eq.graphic.bands_db[3]);
        // 31 Hz and 16 kHz are outside the supplied range.
        assert_eq!(eq.graphic.bands_db[0], 0.0);
        assert_eq!(eq.graphic.bands_db[9], 0.0);
    }

    #[test]
    fn preamp_lines_sum() {
        let eq = parse("Preamp: -3 dB\nPreamp: -2 dB").expect("parse");
        assert!((eq.preamp_db + 5.0).abs() < 0.01);
    }

    #[test]
    fn off_filter_round_trips_disabled() {
        let eq = parse("Filter: OFF PK Fc 1000 Hz Gain 1 dB Q 1").expect("parse");
        assert!(!eq.parametric.bands[0].enabled);
        let exported = export(&eq);
        assert!(exported.contains("Filter: OFF PK"));
        let reparsed = parse(&exported).expect("reparse");
        assert!(!reparsed.parametric.bands[0].enabled);
    }

    #[test]
    fn bandwidth_converts_to_q() {
        let eq = parse("Filter: ON PK Fc 1000 Hz Gain 0 dB BW Oct 1.0").expect("parse");
        let q = eq.parametric.bands[0].q;
        assert!(q > 1.0 && q < 1.5, "q={q}");
    }

    #[test]
    fn k_hz_and_inline_units_parse() {
        let eq = parse("Filter: ON PK Fc 1kHz Gain -2dB Q 1.0").expect("parse");
        assert!((eq.parametric.bands[0].frequency_hz - 1000.0).abs() < 0.01);
    }

    #[test]
    fn unknown_command_and_missing_frequency_report_line_numbers() {
        let error = parse("Preamp: -1 dB\nConvolution: x.wav").unwrap_err();
        assert!(error.to_string().contains("line 2"), "{error}");
        assert!(error.to_string().contains("unsupported"), "{error}");

        let error = parse("Filter: ON PK Fc 1000 Hz Gain 1 dB Q 1\nFilter: ON PK Gain 1 dB Q 1")
            .unwrap_err();
        assert!(error.to_string().contains("line 2"), "{error}");
        assert!(error.to_string().contains("Fc"), "{error}");
    }

    #[test]
    fn too_many_bands_rejected() {
        let mut text = String::new();
        for index in 0..=MAX_PARAMETRIC_BANDS {
            text.push_str(&format!(
                "Filter: ON PK Fc {} Hz Gain 0 dB Q 1\n",
                100 + index
            ));
        }
        let error = parse(&text).unwrap_err();
        assert!(error.to_string().contains("too many"), "{error}");
    }

    #[test]
    fn export_parse_round_trip_preserves_curve() {
        let original = parse(include_str!("../../../fixtures/global-eq.apo")).expect("fixture");
        let exported = export(&original);
        let reparsed = parse(&exported).expect("reparse");
        for frequency in [20.0, 31.0, 100.0, 1000.0, 5000.0, 16000.0, 20000.0] {
            let a = response(&original, frequency);
            let b = response(&reparsed, frequency);
            assert!((a - b).abs() < 0.05, "f={frequency} a={a} b={b}");
        }
    }

    #[test]
    fn empty_output_is_flat() {
        let eq = parse("# nothing\n\n").expect("parse");
        assert!(eq.is_flat());
        assert!(export(&eq).contains("Flat"));
    }
}
