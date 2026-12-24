//! Equalizer APO-compatible configuration parser for Neutrafi.
//!
//! This is deliberately the IIR/GraphicEQ subset the global EQ engine can
//! represent. [`parse`] rejects every unsupported Equalizer APO feature with a
//! line number rather than silently misinterpreting it. [`parse_report`] is the
//! import entry point: valid directives the engine cannot run (Include,
//! Convolution, VST, Device, Stage, Delay, Copy, LoudnessCorrection) are
//! collected as [`SkippedLine`]s instead of failing the file. Malformed lines,
//! unknown commands, If/Else blocks (skipping them would merge both branches),
//! custom IIR, Modal and slope shelves stay errors.

use nf_eq::{
    graphic_gains_for_curve, Channel, EqError, FilterKind, GlobalEq, ParametricBand,
    GRAPHIC_BAND_COUNT, GRAPHIC_FREQUENCIES_HZ, GRAPHIC_Q, MAX_GRAPHIC_GAIN_DB,
    MAX_PARAMETRIC_BANDS, MAX_PARAMETRIC_GAIN_DB, MAX_PREAMP_DB, MIN_PREAMP_DB,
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

/// Comments [`export`] writes above the filters of the graphic bands and above
/// the rest. Equalizer APO ignores them; [`ApoReport::restore_graphic_bands`]
/// reads them back.
const GRAPHIC_SECTION: &str = "# Graphic bands";
const PARAMETRIC_SECTION: &str = "# Parametric bands";

const GRAPHIC_POINT_SHAPE: &str = "GraphicEQ points must be `<frequency> <gain>`";

/// Most GraphicEQ points one line may carry (AutoEQ / Wavelet files use 127).
pub const MAX_GRAPHIC_POINTS: usize = 1_024;

/// A valid Equalizer APO line the engine cannot run, reported instead of
/// failing the whole file.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SkippedLine {
    pub line: usize,
    pub command: String,
    pub reason: String,
}

/// Everything [`parse_report`] found in a configuration.
#[derive(Debug, Clone)]
pub struct ApoReport {
    /// The parsed EQ. `parametric.bands` may exceed [`MAX_PARAMETRIC_BANDS`];
    /// callers check [`ApoReport::over_budget`] before using it.
    pub eq: GlobalEq,
    /// What the Preamp lines add up to. `eq.preamp_db` is this, held in the
    /// range of the engine.
    pub preamp_db: f32,
    /// Line number of the first Preamp line that counts (1 when there is none).
    pub preamp_line: usize,
    /// Line number of each parametric filter, in order.
    pub filter_lines: Vec<usize>,
    /// Points on the GraphicEQ lines (0 when there is none).
    pub graphic_points: usize,
    pub skipped: Vec<SkippedLine>,
    /// Filters in the graphic section of our own export, by index.
    graphic_section: Vec<usize>,
}

impl ApoReport {
    /// True when the file has more parametric filters than the engine holds.
    pub fn over_budget(&self) -> bool {
        self.eq.parametric.bands.len() > MAX_PARAMETRIC_BANDS
    }

    /// Move the filters of the graphic section of our own export back to the
    /// graphic bands, which play exactly the same. One that was edited into
    /// something else stays a parametric filter. Returns how many moved.
    pub fn restore_graphic_bands(&mut self) -> usize {
        let mut moved = 0;
        for index in std::mem::take(&mut self.graphic_section).into_iter().rev() {
            let band = &self.eq.parametric.bands[index];
            if !band.enabled
                || band.kind != FilterKind::Peaking
                || band.q != GRAPHIC_Q
                || band.gain_db.abs() > MAX_GRAPHIC_GAIN_DB
            {
                continue;
            }
            let slot = GRAPHIC_FREQUENCIES_HZ
                .iter()
                .zip(&mut self.eq.graphic.bands_db)
                .find(|(hz, gain)| **hz == band.frequency_hz && **gain == 0.0);
            if let Some((_, gain)) = slot {
                *gain = band.gain_db;
                self.eq.parametric.bands.remove(index);
                self.filter_lines.remove(index);
                moved += 1;
            }
        }
        moved
    }
}

/// Why a known Equalizer APO directive is skipped, or `None` if it is not one.
fn skip_reason(command: &str) -> Option<&'static str> {
    Some(match command {
        "include" => "other files are not read",
        "convolution" => "convolution is not supported",
        "vst" => "VST plug-ins are not supported",
        "device" => "device selection is ignored; the filters apply to every output",
        "stage" => "stage selection is ignored",
        "delay" => "delay is not supported",
        "copy" => "channel copy and mixing are not supported",
        "loudnesscorrection" => "loudness correction is not supported",
        _ => return None,
    })
}

/// Parse an Equalizer APO configuration into the product's global EQ model.
///
/// Strict: a line [`parse_report`] would skip, or a filter past the band
/// budget, is an error with that line's number.
pub fn parse(input: &str) -> Result<GlobalEq, ApoError> {
    let mut report = parse_report(input)?;
    report.restore_graphic_bands();
    let skipped = report.skipped.first().map(|skip| {
        (
            skip.line,
            format!(
                "unsupported Equalizer APO command `{}`: {}",
                skip.command, skip.reason
            ),
        )
    });
    let over = report.filter_lines.get(MAX_PARAMETRIC_BANDS).map(|line| {
        (
            *line,
            format!("too many parametric bands; maximum is {MAX_PARAMETRIC_BANDS}"),
        )
    });
    let first = match (skipped, over) {
        (Some(a), Some(b)) => Some(if a.0 <= b.0 { a } else { b }),
        (a, b) => a.or(b),
    };
    if let Some((line, message)) = first {
        return Err(ApoError::line(line, message));
    }
    report.eq.validate()?;
    Ok(report.eq)
}

/// Parse a configuration for import: skippable directives are reported, every
/// filter is kept (even past the band budget), malformed lines are errors.
pub fn parse_report(input: &str) -> Result<ApoReport, ApoError> {
    let input = strip_mark(input);
    let mut eq = GlobalEq::default();
    eq.graphic.bands_db = vec![0.0; GRAPHIC_BAND_COUNT];
    eq.parametric.bands.clear();
    eq.enabled = true;

    let mut preamp_db = 0.0;
    let mut preamp_line = None;
    let mut current_channel = Channel::Both;
    let mut filter_lines = Vec::new();
    let mut graphic_points = 0;
    let mut skipped = Vec::new();
    let mut in_graphic_section = false;
    let mut graphic_section = Vec::new();

    for (line_index, raw_line) in input.lines().enumerate() {
        let line_number = line_index + 1;
        match raw_line.trim() {
            GRAPHIC_SECTION => in_graphic_section = true,
            PARAMETRIC_SECTION => in_graphic_section = false,
            _ => {}
        }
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
        if current_channel != Channel::Both && matches!(normalized.as_str(), "preamp" | "graphiceq")
        {
            skipped.push(SkippedLine {
                line: line_number,
                command: command.to_string(),
                reason: "it is for one side; only filters can be left or right".to_string(),
            });
        } else if normalized == "preamp" {
            let value = parse_leading_number(rest).map_err(|message| {
                ApoError::line(line_number, format!("invalid Preamp: {message}"))
            })?;
            preamp_db += value;
            preamp_line.get_or_insert(line_number);
        } else if normalized == "graphiceq" {
            let points = parse_graphic_points(rest, line_number)?;
            graphic_points += points.len();
            // Equalizer APO runs every GraphicEQ line, one after the other.
            for (band, gain) in eq
                .graphic
                .bands_db
                .iter_mut()
                .zip(graphic_bands_from_points(&points))
            {
                *band = (*band + gain).clamp(-MAX_GRAPHIC_GAIN_DB, MAX_GRAPHIC_GAIN_DB);
            }
        } else if normalized == "channel" {
            current_channel = parse_channel(rest, line_number)?;
        } else if normalized == "filter" || normalized.starts_with("filter ") {
            if let Some(band) = parse_filter(rest, current_channel, line_number)? {
                if in_graphic_section && band.channel == Channel::Both {
                    graphic_section.push(eq.parametric.bands.len());
                }
                eq.parametric.bands.push(band);
                filter_lines.push(line_number);
            }
        } else if matches!(
            normalized.as_str(),
            "if" | "elseif" | "else" | "endif" | "eval"
        ) {
            return Err(ApoError::line(
                line_number,
                format!("`{command}` blocks are not supported; remove the conditions first"),
            ));
        } else if let Some(reason) = skip_reason(&normalized) {
            skipped.push(SkippedLine {
                line: line_number,
                command: command.to_string(),
                reason: reason.to_string(),
            });
        } else {
            return Err(ApoError::line(
                line_number,
                format!("unsupported Equalizer APO command `{command}`"),
            ));
        }
    }

    eq.preamp_db = preamp_db.clamp(MIN_PREAMP_DB, MAX_PREAMP_DB);
    Ok(ApoReport {
        eq,
        preamp_db,
        preamp_line: preamp_line.unwrap_or(1),
        filter_lines,
        graphic_points,
        skipped,
        graphic_section,
    })
}

/// Export the supported subset in a stable, readable Equalizer APO format.
///
/// Every band is a `Filter` line of its own, the graphic ones too: they are
/// peaking filters that add up, while Equalizer APO's `GraphicEQ` draws one
/// curve through its points and would sound different.
pub fn export(eq: &GlobalEq) -> String {
    let mut output = String::new();
    if eq.preamp_db.abs() > 0.0001 {
        let _ = writeln!(output, "Preamp: {} dB", format_number(eq.preamp_db));
    }

    let mut graphic = eq
        .graphic
        .bands_db
        .iter()
        .zip(GRAPHIC_FREQUENCIES_HZ)
        .filter(|(gain, _)| eq.graphic.enabled && gain.abs() > 0.0001)
        .peekable();
    if graphic.peek().is_some() {
        let _ = writeln!(output, "{GRAPHIC_SECTION}");
        for (gain, frequency) in graphic {
            let _ = writeln!(
                output,
                "Filter: ON PK Fc {} Hz Gain {} dB Q {}",
                format_number(frequency),
                format_number(*gain),
                format_number(GRAPHIC_Q)
            );
        }
        if eq.parametric.enabled && !eq.parametric.bands.is_empty() {
            let _ = writeln!(output, "{PARAMETRIC_SECTION}");
        }
    }

    if eq.parametric.enabled {
        let mut current_channel = Channel::Both;
        for band in &eq.parametric.bands {
            if band.channel != current_channel {
                let label = match band.channel {
                    Channel::Both => "all",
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

/// `text` without the byte order mark that some editors put at the start.
pub fn strip_mark(text: &str) -> &str {
    text.strip_prefix('\u{feff}').unwrap_or(text)
}

fn strip_comment(line: &str) -> &str {
    match line.find('#') {
        Some(index) => &line[..index],
        None => line,
    }
}

/// One `Filter` line. `Ok(None)` is an empty slot (`Filter 11: ON None`), the
/// way REW writes unused filters.
fn parse_filter(
    rest: &str,
    channel: Channel,
    line_number: usize,
) -> Result<Option<ParametricBand>, ApoError> {
    let tokens: Vec<&str> = rest.split_whitespace().collect();
    if tokens.len() == 2 && tokens[1].eq_ignore_ascii_case("none") {
        return Ok(None);
    }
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
        "LS" | "LSC" => FilterKind::LowShelf,
        "HS" | "HSC" => FilterKind::HighShelf,
        "LP" | "LPQ" => FilterKind::LowPass,
        "HP" | "HPQ" => FilterKind::HighPass,
        "NO" | "NOTCH" => FilterKind::Notch,
        "BP" | "BPQ" => FilterKind::BandPass,
        "AP" | "APQ" => FilterKind::AllPass,
        "MODAL" | "IIR" => {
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
    Ok(Some(band))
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

/// The value and an optional `dB`, written together or apart. Anything after
/// them is an error, so a line with two commands run together is not half read.
fn parse_leading_number(rest: &str) -> Result<f32, String> {
    let mut tokens = rest.split_whitespace();
    let token = tokens.next().ok_or("missing value")?;
    let (value, unit) = split_number_and_unit(token)?;
    let unit = unit.or_else(|| tokens.next().map(str::to_ascii_lowercase));
    if let Some(other) = unit.as_deref().filter(|unit| *unit != "db") {
        return Err(format!("unsupported unit `{other}`"));
    }
    match tokens.next() {
        Some(extra) => Err(format!("unexpected `{extra}` after the value")),
        None => Ok(value),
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

fn parse_graphic_points(rest: &str, line_number: usize) -> Result<Vec<(f32, f32)>, ApoError> {
    let mut points: Vec<(f32, f32)> = Vec::new();
    for point in rest.split(';') {
        let point = point.trim();
        if point.is_empty() {
            continue;
        }
        let tokens: Vec<&str> = point.split_whitespace().collect();
        if tokens.len() < 2 {
            return Err(ApoError::line(line_number, GRAPHIC_POINT_SHAPE));
        }
        let (frequency, used) = parse_value_with_units(&tokens, line_number)?;
        let (gain, gain_used) = parse_value_with_units(&tokens[used..], line_number)?;
        if used + gain_used < tokens.len() {
            return Err(ApoError::line(line_number, GRAPHIC_POINT_SHAPE));
        }
        if frequency <= 0.0 {
            return Err(ApoError::line(
                line_number,
                "GraphicEQ frequency must be positive",
            ));
        }
        if points.len() >= MAX_GRAPHIC_POINTS {
            return Err(ApoError::line(
                line_number,
                format!("GraphicEQ supports at most {MAX_GRAPHIC_POINTS} points"),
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
    Ok(points)
}

/// Map a frequency/gain curve onto the 10 graphic bands, so that they play the
/// curve at each band centre: log-frequency interpolation, the level of the
/// nearest end outside the curve's range (as Equalizer APO does), clamped to
/// the graphic gain limit.
/// `points` must be sorted by frequency.
///
/// Points at exactly the 10 centres are the band gains themselves, the way
/// [`export`] writes them.
pub fn graphic_bands_from_points(points: &[(f32, f32)]) -> Vec<f32> {
    if points.is_empty() {
        return vec![0.0; GRAPHIC_BAND_COUNT];
    }
    let bands = GRAPHIC_FREQUENCIES_HZ.map(|center| {
        interpolate_log(points, center).clamp(-MAX_GRAPHIC_GAIN_DB, MAX_GRAPHIC_GAIN_DB)
    });
    if points
        .iter()
        .map(|point| point.0)
        .eq(GRAPHIC_FREQUENCIES_HZ)
    {
        return bands.to_vec();
    }
    graphic_gains_for_curve(bands, MAX_GRAPHIC_GAIN_DB).to_vec()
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

/// A number rounded to 3 decimals without trailing zeros, as the exporter writes it.
pub fn format_number(value: f32) -> String {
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
mod tests;
