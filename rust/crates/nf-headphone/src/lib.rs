//! User-initiated headphone-correction import.
//!
//! Neutrafi v1 ships **no** bundled headphone profiles. The user
//! supplies a file they obtained themselves; this crate parses it, records the
//! exact bytes' SHA-256, and produces an [`nf_profile::HeadphoneCorrection`].
//!
//! Supported inputs:
//!
//! * AutoEQ-style `ParametricEQ.txt`: a `Preamp:` line plus
//!   `Filter N: ON PK|LSC|HSC Fc … Hz Gain … dB Q …` lines. `LSC`/`HSC` map to
//!   the engine's `LS`/`HS` vocabulary; parsing is delegated to `nf-apo`.
//! * AutoEQ-style `GraphicEQ.txt`: `GraphicEQ: f g; f g; …`, optionally with a
//!   `Preamp:` line. Points are kept as a response table rather than fitted to
//!   bands, so the imported curve is preserved exactly.
//! * Two-column CSV/text: `frequency,gain` or `frequency,raw`. Headerless files
//!   are treated as gain tables. A `raw` table is normalised to 0 dB at 1 kHz,
//!   which must lie inside the imported range (no extrapolation).
//!
//! All parse failures are line-numbered where a line exists: non-finite
//! numbers, duplicate/non-monotonic frequencies, unsupported commands, values
//! outside the correction caps (+6 dB boost / −12 dB cut) and malformed
//! points. The original file hash is always stored, even though the bytes are
//! not kept.
//!
//! Nothing here fetches data, reads a vendor database, or accepts proprietary
//! formats. Licence/attribution is the user's responsibility; the Profile's
//! provenance entry says so explicitly.

pub mod eq_file;

use nf_apo::ApoError;
use nf_profile::{
    HeadphoneCorrection, HeadphoneCorrectionKind, ResponsePoint, MAX_CORRECTION_BANDS,
    MAX_CORRECTION_BOOST_DB, MAX_CORRECTION_POINTS, MAX_CORRECTION_PREAMP_DB, MAX_RESPONSE_FREQ_HZ,
    MIN_CORRECTION_GAIN_DB, MIN_CORRECTION_PREAMP_DB, MIN_RESPONSE_FREQ_HZ,
};
use sha2::{Digest, Sha256};
use std::fmt::Write as _;
use std::path::Path;

/// Errors from headphone-correction import.
#[derive(Debug, thiserror::Error)]
pub enum ImportError {
    #[error("line {line}: {message}")]
    Line { line: usize, message: String },
    #[error("{0}")]
    Apo(#[from] ApoError),
    #[error("{0}")]
    Profile(#[from] nf_profile::ProfileError),
    #[error("{0}")]
    Message(String),
    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),
    #[error("file is not valid UTF-8: {0}")]
    Utf8(#[from] std::string::FromUtf8Error),
}

impl ImportError {
    fn line(line: usize, message: impl Into<String>) -> Self {
        Self::Line {
            line,
            message: message.into(),
        }
    }
}

/// Read and import a correction file, hashing the exact bytes read.
///
/// `source` in the resulting correction is the file name; the full path is
/// never stored.
pub fn import_file(
    path: impl AsRef<Path>,
    model_name: &str,
) -> Result<HeadphoneCorrection, ImportError> {
    let path = path.as_ref();
    let bytes = std::fs::read(path)?;
    let sha256 = sha256_hex(&bytes);
    let text = String::from_utf8(bytes)?;
    let source = path
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or("your file")
        .to_string();
    import_text(&text, model_name, &source, &sha256)
}

/// Import correction text with an explicit source label and SHA-256.
///
/// This is the pure entry point used by tests and by callers that already have
/// the file bytes (for example a drag-and-drop handler).
pub fn import_text(
    text: &str,
    model_name: &str,
    source: &str,
    sha256: &str,
) -> Result<HeadphoneCorrection, ImportError> {
    if model_name.trim().is_empty() {
        return Err(ImportError::Message(
            "model name must not be empty".to_string(),
        ));
    }
    if source.trim().is_empty() {
        return Err(ImportError::Message(
            "source label must not be empty".to_string(),
        ));
    }
    let kind = detect_format(text)?;
    let correction = match kind {
        HeadphoneCorrectionKind::Parametric => parse_parametric(text, model_name, source, sha256)?,
        HeadphoneCorrectionKind::Graphic => parse_graphic(text, model_name, source, sha256)?,
        HeadphoneCorrectionKind::Response => {
            parse_response_table(text, model_name, source, sha256)?
        }
    };
    correction.validate()?;
    Ok(correction)
}

/// Detect the supported file shape from its content.
///
/// A file that mixes `GraphicEQ` with parametric `Filter` lines is rejected
/// rather than guessing.
pub fn detect_format(text: &str) -> Result<HeadphoneCorrectionKind, ImportError> {
    let mut has_graphic = false;
    let mut has_filter = false;
    let mut has_preamp = false;
    let mut has_csv = false;

    for raw in text.lines() {
        let line = strip_comment(raw).trim();
        if line.is_empty() {
            continue;
        }
        if let Some((command, _)) = line.split_once(':') {
            let command = command.trim().to_ascii_lowercase();
            if command == "graphiceq" {
                has_graphic = true;
                continue;
            }
            if command == "filter" || command.starts_with("filter ") {
                has_filter = true;
                continue;
            }
            if command == "preamp" {
                has_preamp = true;
                continue;
            }
        }
        if looks_like_csv_row(line) {
            has_csv = true;
        }
    }

    if has_graphic && has_filter {
        return Err(ImportError::Message(
            "file mixes GraphicEQ and parametric Filter commands".to_string(),
        ));
    }
    if has_graphic {
        return Ok(HeadphoneCorrectionKind::Graphic);
    }
    if has_filter {
        return Ok(HeadphoneCorrectionKind::Parametric);
    }
    if has_csv {
        return Ok(HeadphoneCorrectionKind::Response);
    }
    if has_preamp {
        return Err(ImportError::Message(
            "file contains only a Preamp line; expected values or filters".to_string(),
        ));
    }
    Err(ImportError::Message(
        "unrecognized file: expected AutoEQ ParametricEQ, GraphicEQ, or two-column CSV/text"
            .to_string(),
    ))
}

/// SHA-256 of `bytes` as 64 lowercase hex characters.
pub fn sha256_hex(bytes: &[u8]) -> String {
    let digest = Sha256::digest(bytes);
    let mut output = String::with_capacity(64);
    for byte in digest {
        let _ = write!(&mut output, "{byte:02x}");
    }
    output
}

fn parse_parametric(
    text: &str,
    model_name: &str,
    source: &str,
    sha256: &str,
) -> Result<HeadphoneCorrection, ImportError> {
    let mut normalized = String::with_capacity(text.len());
    for raw in text.lines() {
        normalized.push_str(&rewrite_filter_aliases(strip_comment(raw).trim()));
        normalized.push('\n');
    }
    let report = nf_apo::parse_report(&normalized)?;
    if let Some(skip) = report.skipped.first() {
        return Err(ImportError::line(
            skip.line,
            format!("unsupported command `{}`", skip.command),
        ));
    }
    parametric_correction(&report, text, model_name, source, sha256)
}

/// A parametric correction from parsed filters, with the correction caps
/// checked against each filter's line.
fn parametric_correction(
    report: &nf_apo::ApoReport,
    text: &str,
    model_name: &str,
    source: &str,
    sha256: &str,
) -> Result<HeadphoneCorrection, ImportError> {
    let eq = &report.eq;
    let band_lines = &report.filter_lines;
    if band_lines.is_empty() {
        return Err(ImportError::Message(
            "parametric import found no Filter lines".to_string(),
        ));
    }
    if report.graphic_points > 0 {
        return Err(ImportError::Message(
            "file mixes GraphicEQ and parametric Filter commands".to_string(),
        ));
    }
    if eq.parametric.bands.len() > MAX_CORRECTION_BANDS {
        return Err(ImportError::Line {
            line: band_lines[MAX_CORRECTION_BANDS],
            message: format!(
                "too many correction bands ({}); maximum is {MAX_CORRECTION_BANDS}",
                eq.parametric.bands.len()
            ),
        });
    }
    for (index, band) in eq.parametric.bands.iter().enumerate() {
        let line = band_lines[index];
        if band.kind.uses_gain() {
            if band.gain_db > MAX_CORRECTION_BOOST_DB {
                return Err(ImportError::line(
                    line,
                    format!(
                        "gain +{} dB exceeds the +{MAX_CORRECTION_BOOST_DB} dB correction boost cap",
                        band.gain_db
                    ),
                ));
            }
            if band.gain_db < MIN_CORRECTION_GAIN_DB {
                return Err(ImportError::line(
                    line,
                    format!(
                        "gain {} dB exceeds the {MIN_CORRECTION_GAIN_DB} dB correction cut cap",
                        band.gain_db
                    ),
                ));
            }
        }
    }

    let preamp_line = text
        .lines()
        .position(|raw| {
            strip_comment(raw)
                .split_once(':')
                .is_some_and(|(command, _)| command.trim().eq_ignore_ascii_case("preamp"))
        })
        .map_or(1, |index| index + 1);
    if !eq.preamp_db.is_finite()
        || eq.preamp_db < MIN_CORRECTION_PREAMP_DB
        || eq.preamp_db > MAX_CORRECTION_PREAMP_DB
    {
        return Err(ImportError::line(
            preamp_line,
            format!(
                "preamp {} dB is outside {MIN_CORRECTION_PREAMP_DB}..{MAX_CORRECTION_PREAMP_DB} dB",
                eq.preamp_db
            ),
        ));
    }

    Ok(HeadphoneCorrection {
        model_name: model_name.to_string(),
        source: source.to_string(),
        file_sha256: sha256.to_string(),
        kind: HeadphoneCorrectionKind::Parametric,
        bands: eq.parametric.bands.clone(),
        points: Vec::new(),
        preamp_db: eq.preamp_db,
    })
}

fn parse_graphic(
    text: &str,
    model_name: &str,
    source: &str,
    sha256: &str,
) -> Result<HeadphoneCorrection, ImportError> {
    let mut points: Vec<ResponsePoint> = Vec::new();
    let mut point_lines: Vec<usize> = Vec::new();
    let mut preamp_db = 0.0_f64;
    let mut preamp_line = 1;
    let mut found = false;

    for (index, raw) in text.lines().enumerate() {
        let line_number = index + 1;
        let line = strip_comment(raw).trim();
        if line.is_empty() {
            continue;
        }
        let Some((command, rest)) = line.split_once(':') else {
            return Err(ImportError::line(
                line_number,
                "expected `Command: parameters`",
            ));
        };
        let command = command.trim().to_ascii_lowercase();
        if command == "graphiceq" {
            if found {
                return Err(ImportError::line(
                    line_number,
                    "only one GraphicEQ line is supported",
                ));
            }
            found = true;
            for segment in rest.split(';') {
                let segment = segment.trim();
                if segment.is_empty() {
                    continue;
                }
                let fields: Vec<&str> = segment.split_whitespace().collect();
                if fields.len() != 2 {
                    return Err(ImportError::line(
                        line_number,
                        "GraphicEQ points must be `<frequency> <gain>`",
                    ));
                }
                let frequency = parse_finite(fields[0], line_number, "frequency")?;
                let gain = parse_finite(fields[1], line_number, "gain")?;
                push_point(&mut points, &mut point_lines, line_number, frequency, gain)?;
            }
        } else if command == "preamp" {
            preamp_db += parse_preamp(rest, line_number)?;
            if preamp_line == 1 {
                preamp_line = line_number;
            }
        } else {
            return Err(ImportError::line(
                line_number,
                format!("unsupported command `{command}`"),
            ));
        }
    }

    if !found {
        return Err(ImportError::Message(
            "graphic import found no GraphicEQ line".to_string(),
        ));
    }
    validate_points(&points, &point_lines)?;
    validate_preamp(preamp_db, preamp_line)?;

    Ok(HeadphoneCorrection {
        model_name: model_name.to_string(),
        source: source.to_string(),
        file_sha256: sha256.to_string(),
        kind: HeadphoneCorrectionKind::Graphic,
        bands: Vec::new(),
        points,
        preamp_db: preamp_db as f32,
    })
}

fn parse_response_table(
    text: &str,
    model_name: &str,
    source: &str,
    sha256: &str,
) -> Result<HeadphoneCorrection, ImportError> {
    let (points, point_lines) = table_points(text)?;
    validate_points(&points, &point_lines)?;

    Ok(HeadphoneCorrection {
        model_name: model_name.to_string(),
        source: source.to_string(),
        file_sha256: sha256.to_string(),
        kind: HeadphoneCorrectionKind::Response,
        bands: Vec::new(),
        points,
        preamp_db: 0.0,
    })
}

/// The rows of a two-column table (a `raw` table normalised to 0 dB at 1 kHz)
/// and their line numbers, before the correction caps are applied.
fn table_points(text: &str) -> Result<(Vec<ResponsePoint>, Vec<usize>), ImportError> {
    let mut points: Vec<ResponsePoint> = Vec::new();
    let mut point_lines: Vec<usize> = Vec::new();
    let mut raw_mode = false;
    let mut saw_header = false;
    let mut saw_data = false;

    for (index, raw) in text.lines().enumerate() {
        let line_number = index + 1;
        let line = strip_comment(raw).trim();
        if line.is_empty() {
            continue;
        }
        let fields = split_fields(line);
        if fields.len() < 2 {
            return Err(ImportError::line(
                line_number,
                "expected two columns: `frequency,gain` or `frequency,raw`",
            ));
        }
        let frequency = fields[0].parse::<f64>();
        if frequency.is_err() {
            if !saw_header && !saw_data {
                saw_header = true;
                raw_mode = fields[1].to_ascii_lowercase().contains("raw");
                continue;
            }
            return Err(ImportError::line(
                line_number,
                format!("`{}` is not a frequency", fields[0]),
            ));
        }
        saw_data = true;
        if fields.len() != 2 {
            return Err(ImportError::line(
                line_number,
                format!("expected two columns, got {}", fields.len()),
            ));
        }
        let frequency = parse_finite(fields[0], line_number, "frequency")?;
        let gain = parse_finite(fields[1], line_number, "gain")?;
        // In raw mode the value is an absolute level; cap-check after
        // normalising to 0 dB at 1 kHz.
        push_point_allow_raw(&mut points, &mut point_lines, line_number, frequency, gain)?;
    }

    if !saw_data {
        return Err(ImportError::Message(
            "response table contains no data rows".to_string(),
        ));
    }
    if raw_mode {
        let reference = interpolate_points(&points, 1_000.0).ok_or_else(|| {
            ImportError::line(1, "raw response must cover 1 kHz to be normalised")
        })?;
        for point in &mut points {
            point.db -= reference as f32;
        }
    }
    Ok((points, point_lines))
}

fn push_point(
    points: &mut Vec<ResponsePoint>,
    lines: &mut Vec<usize>,
    line: usize,
    frequency: f64,
    gain: f64,
) -> Result<(), ImportError> {
    push_point_allow_raw(points, lines, line, frequency, gain)?;
    if gain > MAX_CORRECTION_BOOST_DB as f64 {
        return Err(ImportError::line(
            line,
            format!(
                "gain +{gain} dB exceeds the +{MAX_CORRECTION_BOOST_DB} dB correction boost cap"
            ),
        ));
    }
    if gain < MIN_CORRECTION_GAIN_DB as f64 {
        return Err(ImportError::line(
            line,
            format!("gain {gain} dB exceeds the {MIN_CORRECTION_GAIN_DB} dB correction cut cap"),
        ));
    }
    Ok(())
}

fn push_point_allow_raw(
    points: &mut Vec<ResponsePoint>,
    lines: &mut Vec<usize>,
    line: usize,
    frequency: f64,
    gain: f64,
) -> Result<(), ImportError> {
    if frequency < MIN_RESPONSE_FREQ_HZ as f64 || frequency > MAX_RESPONSE_FREQ_HZ as f64 {
        return Err(ImportError::line(
            line,
            format!(
                "frequency {frequency} Hz is outside {}..{} Hz",
                MIN_RESPONSE_FREQ_HZ, MAX_RESPONSE_FREQ_HZ
            ),
        ));
    }
    if let Some(previous) = points.last() {
        if frequency <= previous.hz as f64 {
            return Err(ImportError::line(
                line,
                format!(
                    "frequencies must be strictly increasing (previous {} Hz, got {frequency} Hz)",
                    previous.hz
                ),
            ));
        }
    }
    points.push(ResponsePoint {
        hz: frequency as f32,
        db: gain as f32,
    });
    lines.push(line);
    Ok(())
}

fn validate_points(points: &[ResponsePoint], lines: &[usize]) -> Result<(), ImportError> {
    if points.len() < 2 || points.len() > MAX_CORRECTION_POINTS {
        return Err(ImportError::Message(format!(
            "response table needs between 2 and {MAX_CORRECTION_POINTS} points (got {})",
            points.len()
        )));
    }
    for (index, point) in points.iter().enumerate() {
        if !point.db.is_finite()
            || point.db < MIN_CORRECTION_GAIN_DB
            || point.db > MAX_CORRECTION_BOOST_DB
        {
            let line = lines.get(index).copied().unwrap_or(1);
            if point.db > MAX_CORRECTION_BOOST_DB {
                return Err(ImportError::line(
                    line,
                    format!(
                        "gain +{} dB exceeds the +{MAX_CORRECTION_BOOST_DB} dB correction boost cap",
                        point.db
                    ),
                ));
            }
            if point.db < MIN_CORRECTION_GAIN_DB {
                return Err(ImportError::line(
                    line,
                    format!(
                        "gain {} dB exceeds the {MIN_CORRECTION_GAIN_DB} dB correction cut cap",
                        point.db
                    ),
                ));
            }
            return Err(ImportError::line(
                line,
                format!("gain {} dB is not finite", point.db),
            ));
        }
    }
    Ok(())
}

fn validate_preamp(preamp_db: f64, line: usize) -> Result<(), ImportError> {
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

fn parse_preamp(rest: &str, line: usize) -> Result<f64, ImportError> {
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

fn parse_finite(token: &str, line: usize, what: &str) -> Result<f64, ImportError> {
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

fn rewrite_filter_aliases(line: &str) -> String {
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

fn strip_comment(line: &str) -> &str {
    match line.find('#') {
        Some(index) => &line[..index],
        None => line,
    }
}

fn split_fields(line: &str) -> Vec<&str> {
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

fn looks_like_csv_row(line: &str) -> bool {
    let has_delimiter = line.contains(',') || line.contains(';') || line.contains('\t');
    let fields = split_fields(line);
    fields.len() >= 2 && (has_delimiter || fields[0].parse::<f64>().is_ok())
}

fn interpolate_points(points: &[ResponsePoint], frequency: f64) -> Option<f64> {
    if points.len() < 2 {
        return None;
    }
    let first = points.first()?;
    let last = points.last()?;
    if frequency < first.hz as f64 || frequency > last.hz as f64 {
        return None;
    }
    for point in points {
        if (point.hz as f64 - frequency).abs() < 1e-6 {
            return Some(point.db as f64);
        }
    }
    for pair in points.windows(2) {
        let (low, high) = (pair[0], pair[1]);
        if frequency >= low.hz as f64 && frequency <= high.hz as f64 {
            let span = (high.hz as f64 / low.hz as f64).ln();
            if span.abs() < f64::EPSILON {
                return Some(high.db as f64);
            }
            let t = (frequency / low.hz as f64).ln() / span;
            return Some(low.db as f64 + (high.db as f64 - low.db as f64) * t);
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    const PARAMETRIC: &str = include_str!("../../../fixtures/headphones/synthetic-parametric.txt");
    const GRAPHIC: &str = include_str!("../../../fixtures/headphones/synthetic-graphic.txt");
    const RAW_CSV: &str = include_str!("../../../fixtures/headphones/synthetic-raw.csv");
    const GAIN_CSV: &str = include_str!("../../../fixtures/headphones/synthetic-gain.csv");
    const PARAMETRIC_SHA: &str = "97ead2eed70156bcbc0af9ba43a9edde4d935adc22138ee90dcf86b6994d73d1";

    fn fixture_path(name: &str) -> std::path::PathBuf {
        std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../fixtures/headphones")
            .join(name)
    }

    #[test]
    fn sha256_hex_matches_known_values() {
        assert_eq!(
            sha256_hex(b""),
            "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
        );
        assert_eq!(sha256_hex(PARAMETRIC.as_bytes()), PARAMETRIC_SHA);
    }

    #[test]
    fn detects_each_supported_format() {
        assert_eq!(
            detect_format(PARAMETRIC).unwrap(),
            HeadphoneCorrectionKind::Parametric
        );
        assert_eq!(
            detect_format(GRAPHIC).unwrap(),
            HeadphoneCorrectionKind::Graphic
        );
        assert_eq!(
            detect_format(RAW_CSV).unwrap(),
            HeadphoneCorrectionKind::Response
        );
        assert_eq!(
            detect_format(GAIN_CSV).unwrap(),
            HeadphoneCorrectionKind::Response
        );
    }

    #[test]
    fn imports_parametric_aliases_and_shape() {
        let correction = import_text(
            PARAMETRIC,
            "My HD 600",
            "synthetic-parametric.txt",
            PARAMETRIC_SHA,
        )
        .expect("import");
        assert_eq!(correction.kind, HeadphoneCorrectionKind::Parametric);
        assert_eq!(correction.model_name, "My HD 600");
        assert_eq!(correction.source, "synthetic-parametric.txt");
        assert_eq!(correction.file_sha256, PARAMETRIC_SHA);
        assert!((correction.preamp_db + 6.0).abs() < 1e-6);
        assert_eq!(correction.bands.len(), 4);
        assert_eq!(correction.bands[0].kind, nf_eq::FilterKind::LowShelf);
        assert_eq!(correction.bands[3].kind, nf_eq::FilterKind::HighShelf);
        assert_eq!(correction.bands[2].frequency_hz, 3_000.0);
        assert_eq!(correction.suggested_headroom_db(), 5.5);
        assert!(correction.to_global_eq().is_some());
    }

    #[test]
    fn imports_graphic_points_without_fitting() {
        let correction = import_text(
            GRAPHIC,
            "Graphic test",
            "synthetic-graphic.txt",
            PARAMETRIC_SHA,
        )
        .expect("import");
        assert_eq!(correction.kind, HeadphoneCorrectionKind::Graphic);
        assert_eq!(correction.points.len(), 11);
        assert!((correction.preamp_db + 1.5).abs() < 1e-6);
        assert!((correction.point_response_db(20.0).unwrap() + 6.0).abs() < 1e-6);
        assert!(correction.point_response_db(1_000.0).unwrap().abs() < 1e-6);
        assert!(correction.point_response_db(20_000.0).is_some());
        assert!(correction.point_response_db(19_999.0).is_some());
        assert!(correction.point_response_db(20_001.0).is_none());
        assert!(correction.point_response_db(19.0).is_none());
        assert!(correction.to_global_eq().is_none());
    }

    #[test]
    fn imports_raw_csv_normalised_to_one_khz() {
        let correction =
            import_text(RAW_CSV, "Raw test", "synthetic-raw.csv", PARAMETRIC_SHA).expect("import");
        assert_eq!(correction.kind, HeadphoneCorrectionKind::Response);
        assert!(correction.bands.is_empty());
        assert_eq!(correction.points.len(), 11);
        assert!((correction.point_response_db(1_000.0).unwrap()).abs() < 1e-6);
        let low = correction.point_response_db(20.0).unwrap();
        assert!((low + 1.5).abs() < 1e-4, "low {low}");
        let high = correction.point_response_db(20_000.0).unwrap();
        assert!((high + 7.0).abs() < 1e-4, "high {high}");
        assert!((correction.preamp_db).abs() < 1e-6);
    }

    #[test]
    fn imports_gain_csv_verbatim() {
        let correction = import_text(GAIN_CSV, "Gain test", "synthetic-gain.csv", PARAMETRIC_SHA)
            .expect("import");
        assert_eq!(correction.kind, HeadphoneCorrectionKind::Response);
        assert!((correction.point_response_db(20.0).unwrap() - 5.0).abs() < 1e-6);
        assert!((correction.point_response_db(20_000.0).unwrap() + 5.0).abs() < 1e-6);
    }

    #[test]
    fn import_file_hashes_exact_bytes() {
        let correction = import_file(fixture_path("synthetic-parametric.txt"), "File test")
            .expect("import file");
        assert_eq!(correction.file_sha256, PARAMETRIC_SHA);
        assert_eq!(correction.source, "synthetic-parametric.txt");
        assert_eq!(correction.bands.len(), 4);
    }

    #[test]
    fn parametric_boost_cap_is_line_numbered() {
        let text = "Preamp: -6.0 dB\nFilter 1: ON PK Fc 100 Hz Gain 7.0 dB Q 1.0\n";
        let error = import_text(text, "Test", "file", &"a".repeat(64)).unwrap_err();
        let message = error.to_string();
        assert!(message.contains("line 2"), "{message}");
        assert!(message.contains("boost cap"), "{message}");
    }

    #[test]
    fn parametric_cut_cap_is_line_numbered() {
        let text = "Preamp: -6.0 dB\nFilter 1: ON PK Fc 100 Hz Gain -13.0 dB Q 1.0\n";
        let error = import_text(text, "Test", "file", &"a".repeat(64)).unwrap_err();
        assert!(error.to_string().contains("line 2"), "{error}");
        assert!(error.to_string().contains("cut cap"), "{error}");
    }

    #[test]
    fn graphic_non_monotonic_and_duplicate_are_rejected() {
        let text = "# header\nGraphicEQ: 100 0.0; 50 1.0; 1000 0.0\n";
        let error = import_text(text, "Test", "file", &"a".repeat(64)).unwrap_err();
        assert!(error.to_string().contains("line 2"), "{error}");
        assert!(error.to_string().contains("strictly increasing"), "{error}");

        let text = "# header\nGraphicEQ: 100 0.0; 100 1.0; 1000 0.0\n";
        let error = import_text(text, "Test", "file", &"a".repeat(64)).unwrap_err();
        assert!(error.to_string().contains("line 2"), "{error}");
        assert!(error.to_string().contains("strictly increasing"), "{error}");
    }

    #[test]
    fn graphic_nan_and_out_of_range_are_line_numbered() {
        let text = "GraphicEQ: 20 NaN; 1000 0.0\n";
        let error = import_text(text, "Test", "file", &"a".repeat(64)).unwrap_err();
        assert!(error.to_string().contains("line 1"), "{error}");
        assert!(error.to_string().contains("finite"), "{error}");

        let text = "GraphicEQ: 20 8.0; 1000 0.0\n";
        let error = import_text(text, "Test", "file", &"a".repeat(64)).unwrap_err();
        assert!(error.to_string().contains("line 1"), "{error}");
        assert!(error.to_string().contains("boost cap"), "{error}");
    }

    #[test]
    fn csv_errors_are_line_numbered() {
        let text = "frequency,gain\n20,0.0\n10,1.0\n";
        let error = import_text(text, "Test", "file", &"a".repeat(64)).unwrap_err();
        assert!(error.to_string().contains("line 3"), "{error}");
        assert!(error.to_string().contains("strictly increasing"), "{error}");

        let text = "frequency,gain\n20,7.0\n1000,0.0\n";
        let error = import_text(text, "Test", "file", &"a".repeat(64)).unwrap_err();
        assert!(error.to_string().contains("line 2"), "{error}");
        assert!(error.to_string().contains("boost cap"), "{error}");
    }

    #[test]
    fn raw_csv_must_cover_one_khz_and_never_extrapolates() {
        let text = "frequency,raw\n20,90.0\n100,89.0\n";
        let error = import_text(text, "Test", "file", &"a".repeat(64)).unwrap_err();
        assert!(error.to_string().contains("line 1"), "{error}");
        assert!(error.to_string().contains("1 kHz"), "{error}");
    }

    #[test]
    fn positive_preamp_is_rejected_with_a_line() {
        let text = "# header\nGraphicEQ: 20 0.0; 1000 0.0\nPreamp: 2.0 dB\n";
        let error = import_text(text, "Test", "file", &"a".repeat(64)).unwrap_err();
        assert!(error.to_string().contains("line 3"), "{error}");
        assert!(error.to_string().contains("preamp"), "{error}");
    }

    #[test]
    fn unsupported_and_empty_inputs_are_rejected() {
        assert!(import_text("Hello world", "Test", "file", &"a".repeat(64)).is_err());
        assert!(import_text("Preamp: -6 dB\n", "Test", "file", &"a".repeat(64)).is_err());
        assert!(import_text(PARAMETRIC, "", "file", &"a".repeat(64)).is_err());
        assert!(import_text(PARAMETRIC, "Test", "", &"a".repeat(64)).is_err());
    }

    #[test]
    fn mixed_graphic_and_parametric_is_rejected() {
        let text = "GraphicEQ: 20 0.0; 1000 0.0\nFilter 1: ON PK Fc 100 Hz Gain 1 dB Q 1\n";
        let error = import_text(text, "Test", "file", &"a".repeat(64)).unwrap_err();
        assert!(error.to_string().contains("mixes"), "{error}");
    }

    #[test]
    fn invalid_sha_is_reported_by_profile_validation() {
        let error = import_text(PARAMETRIC, "Test", "file", "not-a-hash").unwrap_err();
        assert!(matches!(
            error,
            ImportError::Profile(nf_profile::ProfileError::InvalidSha256 { .. })
        ));
    }

    #[test]
    fn headerless_two_column_csv_is_a_gain_table() {
        let text = "20,1.0\n1000,0.0\n20000,-2.0\n";
        let correction = import_text(text, "Test", "file", &"a".repeat(64)).expect("import");
        assert_eq!(correction.kind, HeadphoneCorrectionKind::Response);
        assert!((correction.point_response_db(20.0).unwrap() - 1.0).abs() < 1e-6);
    }

    use proptest::prelude::*;

    const APO: &str = include_str!("../../../fixtures/global-eq.apo");
    const REW: &str = include_str!("../../../fixtures/eq/rew-filter-settings.txt");

    fn env_cases(default: u32) -> u32 {
        std::env::var("PROPTEST_CASES")
            .ok()
            .and_then(|value| value.parse().ok())
            .unwrap_or(default)
    }

    #[derive(Debug, Clone)]
    enum TextMutation {
        Flip(usize, u8),
        Truncate(usize),
        Insert(usize, String),
        DuplicateLine(usize),
        DeleteLine(usize),
        Separator(usize, String),
    }

    fn text_mutation() -> impl Strategy<Value = TextMutation> {
        prop_oneof![
            (any::<usize>(), any::<u8>()).prop_map(|(at, byte)| TextMutation::Flip(at, byte)),
            any::<usize>().prop_map(TextMutation::Truncate),
            (
                any::<usize>(),
                prop::sample::select(vec![
                    "NaN",
                    "inf",
                    "-inf",
                    "1e309",
                    "999999999999",
                    "\n",
                    " ",
                    ",",
                    ";",
                    "\t",
                    "[",
                    "\"",
                    "\u{feff}",
                ]),
            )
                .prop_map(|(at, token)| TextMutation::Insert(at, token.to_string())),
            any::<usize>().prop_map(TextMutation::DuplicateLine),
            any::<usize>().prop_map(TextMutation::DeleteLine),
            (
                any::<usize>(),
                prop::sample::select(vec![",", ";", "\t", " ", "\u{00a0}", "|"]),
            )
                .prop_map(|(at, separator)| TextMutation::Separator(at, separator.to_string())),
        ]
    }

    fn apply_text_mutation(text: String, mutation: &TextMutation) -> String {
        match mutation {
            TextMutation::Flip(at, byte) => {
                let mut bytes = text.into_bytes();
                if !bytes.is_empty() {
                    let index = at % bytes.len();
                    bytes[index] ^= byte;
                }
                String::from_utf8_lossy(&bytes).into_owned()
            }
            TextMutation::Truncate(at) => {
                let bytes = text.into_bytes();
                let cut = at % (bytes.len() + 1);
                String::from_utf8_lossy(&bytes[..cut]).into_owned()
            }
            TextMutation::Insert(at, token) => {
                let mut bytes = text.into_bytes();
                let index = at % (bytes.len() + 1);
                bytes.splice(index..index, token.bytes());
                String::from_utf8_lossy(&bytes).into_owned()
            }
            TextMutation::DuplicateLine(at) => {
                let mut lines: Vec<&str> = text.lines().collect();
                if lines.is_empty() {
                    return text;
                }
                let index = at % lines.len();
                let duplicate = lines[index];
                lines.insert(index, duplicate);
                let mut out = lines.join("\n");
                out.push('\n');
                out
            }
            TextMutation::DeleteLine(at) => {
                let mut lines: Vec<&str> = text.lines().collect();
                if lines.is_empty() {
                    return text;
                }
                let index = at % lines.len();
                lines.remove(index);
                lines.join("\n")
            }
            TextMutation::Separator(at, separator) => {
                let separators = text
                    .chars()
                    .filter(|ch| matches!(ch, ',' | ';' | '\t' | ' '))
                    .count();
                if separators == 0 {
                    return text;
                }
                let target = at % separators;
                let mut result = String::with_capacity(text.len() + separator.len());
                let mut ordinal = 0;
                for ch in text.chars() {
                    if matches!(ch, ',' | ';' | '\t' | ' ') {
                        if ordinal == target {
                            result.push_str(separator);
                        } else {
                            result.push(ch);
                        }
                        ordinal += 1;
                    } else {
                        result.push(ch);
                    }
                }
                result
            }
        }
    }

    fn mutated_text(sample: &str) -> impl Strategy<Value = String> {
        let sample = sample.to_string();
        prop::collection::vec(text_mutation(), 0..=4).prop_map(move |mutations| {
            mutations.iter().fold(sample.clone(), |text, mutation| {
                apply_text_mutation(text, mutation)
            })
        })
    }

    fn exercise_importers(text: &str) {
        let hash = "a".repeat(64);
        let _ = detect_format(text);
        let _ = import_text(text, "Parser test", "sample.txt", &hash);
        let _ = crate::eq_file::detect_eq_format(text);
        let _ = crate::eq_file::import_eq_text(text, "sample.txt");
    }

    proptest! {
        #![proptest_config(ProptestConfig { cases: env_cases(64), ..ProptestConfig::default() })]

        #[test]
        fn importers_never_panic_on_arbitrary_bytes(bytes in prop::collection::vec(any::<u8>(), 0..300)) {
            let text = String::from_utf8_lossy(&bytes);
            exercise_importers(&text);
        }

        #[test]
        fn importers_never_panic_on_mutated_parametric(text in mutated_text(PARAMETRIC)) {
            exercise_importers(&text);
        }

        #[test]
        fn importers_never_panic_on_mutated_graphic(text in mutated_text(GRAPHIC)) {
            exercise_importers(&text);
        }

        #[test]
        fn importers_never_panic_on_mutated_gain_csv(text in mutated_text(GAIN_CSV)) {
            exercise_importers(&text);
        }

        #[test]
        fn importers_never_panic_on_mutated_raw_csv(text in mutated_text(RAW_CSV)) {
            exercise_importers(&text);
        }

        #[test]
        fn importers_never_panic_on_mutated_apo(text in mutated_text(APO)) {
            exercise_importers(&text);
        }

        #[test]
        fn importers_never_panic_on_mutated_rew(text in mutated_text(REW)) {
            exercise_importers(&text);
        }
    }
}
