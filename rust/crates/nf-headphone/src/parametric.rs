use super::{rewrite_filter_aliases, strip_comment, ImportError};
use nf_profile::{
    HeadphoneCorrection, HeadphoneCorrectionKind, MAX_CORRECTION_BANDS, MAX_CORRECTION_PREAMP_DB,
    MAX_ROOM_CORRECTION_BOOST_DB, MIN_CORRECTION_PREAMP_DB, MIN_ROOM_CORRECTION_GAIN_DB,
};

pub(crate) fn parse_parametric(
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
pub(crate) fn parametric_correction(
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
            if band.gain_db > MAX_ROOM_CORRECTION_BOOST_DB {
                return Err(ImportError::line(
                    line,
                    format!(
                        "gain +{} dB exceeds the +{MAX_ROOM_CORRECTION_BOOST_DB} dB correction boost cap",
                        band.gain_db
                    ),
                ));
            }
            if band.gain_db < MIN_ROOM_CORRECTION_GAIN_DB {
                return Err(ImportError::line(
                    line,
                    format!(
                        "gain {} dB exceeds the {MIN_ROOM_CORRECTION_GAIN_DB} dB correction cut cap",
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
