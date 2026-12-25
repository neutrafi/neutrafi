//! User-initiated headphone-correction import.
//!
//! Neutrafi v1 ships **no** bundled headphone profiles. The user
//! supplies a file they obtained themselves; this crate parses it, records the
//! exact bytes' SHA-256, and produces an [`nf_profile::HeadphoneCorrection`].
//!
//! Supported inputs:
//!
//! * AutoEQ-style `ParametricEQ.txt`: a `Preamp:` line plus
//!   `Filter N: ON PK|LSC|HSC Fc … Hz Gain … dB Q …` lines, parsed by `nf-apo`.
//! * AutoEQ-style `GraphicEQ.txt`: `GraphicEQ: f g; f g; …`, optionally with a
//!   `Preamp:` line. Points are kept as a response table, so the imported curve
//!   is stored exactly; ten graphic bands approximate it when it plays.
//! * Two-column CSV/text: `frequency,gain` or `frequency,raw`. Headerless files
//!   are treated as gain tables. A `raw` table is the measured response of a
//!   headphone. The correction made from it is the difference to
//!   [`nf_target::headphone_reference_db`], 0 dB at 1 kHz, which must lie
//!   inside the measured range (no extrapolation).
//!
//! All parse failures are line-numbered where a line exists: non-finite
//! numbers, duplicate/non-monotonic frequencies, unsupported commands, values
//! outside the headphone correction caps (±20 dB) and malformed points. The
//! original file hash is always stored, even though the bytes are not kept.
//!
//! Nothing here fetches data, reads a vendor database, or accepts proprietary
//! formats. Licence/attribution is the user's responsibility; the Profile's
//! provenance entry says so explicitly.
use nf_apo::ApoError;
use nf_profile::{HeadphoneCorrection, HeadphoneCorrectionKind};

use sha2::{Digest, Sha256};

use std::fmt::Write as _;
use std::path::Path;

pub mod eq_file;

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
    let text = nf_apo::strip_mark(text);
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

mod graphic;
mod parametric;
mod points;
#[cfg(test)]
mod tests;
mod text;
use graphic::{parse_graphic, parse_response_table, read_table, Table};
use parametric::{parametric_correction, parse_parametric};
use points::{
    interpolate_points, push_point, push_point_allow_raw, validate_point_count, validate_points,
};
use text::{
    looks_like_csv_row, parse_finite, parse_preamp, split_fields, strip_comment, validate_preamp,
};
