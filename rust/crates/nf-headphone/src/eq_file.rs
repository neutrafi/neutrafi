//! EQ files for the Sound tab: format detection, import preview and export.
//!
//! The format is detected from the text, never from the file name:
//!
//! * Equalizer APO config: any APO command set (Channel, Include, …). Valid
//!   directives the engine cannot run are reported as skipped lines.
//! * REW filter settings: the `Filter Settings file` / `Room EQ V…` export.
//!   Its header is metadata and is ignored; `Filter N: ON None` slots are empty.
//! * AutoEQ ParametricEQ: only `Preamp` and numbered `Filter N:` lines.
//! * GraphicEQ (AutoEQ, Wavelet): only `GraphicEQ` and `Preamp` lines.
//! * Two-column CSV: `frequency,gain` rows, or a headphone measurement with
//!   `frequency,raw` rows, which becomes the correction made from it.
//!
//! JSON (for example eqMac) and INI-style (for example Peace `.peace`) presets
//! are recognised and refused as not supported yet: their layouts are not
//! publicly documented, and guessing would import the wrong sound.

use crate::{
    import_text, parametric_correction, read_table, sha256_hex, strip_comment, ImportError, Table,
};
use nf_apo::{format_number, SkippedLine};
use nf_eq::{Channel, EqEngine, FilterKind, GlobalEq, MAX_PARAMETRIC_BANDS};
use nf_profile::HeadphoneCorrection;
use serde::{Deserialize, Serialize};
use std::fmt::Write as _;

/// A supported EQ file format.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum EqFileFormat {
    Apo,
    Rew,
    AutoEq,
    GraphicEq,
    Csv,
}

impl EqFileFormat {
    pub fn label(self) -> &'static str {
        match self {
            Self::Apo => "Equalizer APO config",
            Self::Rew => "REW filter settings",
            Self::AutoEq => "AutoEQ ParametricEQ",
            Self::GraphicEq => "GraphicEQ",
            Self::Csv => "Frequency / gain table",
        }
    }
}

/// What an EQ file becomes, shown in the import sheet before anything changes.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct EqImport {
    pub format: EqFileFormat,
    pub format_label: String,
    pub sha256: String,
    /// The file as an EQ. `parametric.bands` holds every filter, even past
    /// the budget; `over_budget` says when it does not fit.
    pub eq: GlobalEq,
    /// Filters in the file, with those that become graphic bands again.
    pub filter_count: usize,
    /// GraphicEQ or table points (mapped onto the 10 graphic bands for EQ).
    pub point_count: usize,
    pub max_filters: usize,
    pub over_budget: bool,
    pub skipped: Vec<SkippedLine>,
    /// The same file as a headphone correction, when it fits the correction
    /// caps; otherwise `correction_error` says why not.
    pub correction: Option<HeadphoneCorrection>,
    pub correction_error: Option<String>,
}

/// Detect the format of an EQ file from its content.
pub fn detect_eq_format(text: &str) -> Result<EqFileFormat, ImportError> {
    let lines: Vec<&str> = text
        .lines()
        .map(|raw| strip_comment(raw).trim())
        .filter(|line| !line.is_empty())
        .collect();
    let Some(first) = lines.first() else {
        if text
            .lines()
            .any(|raw| raw.trim() == "# Flat / no active EQ")
        {
            return Ok(EqFileFormat::Apo);
        }
        return Err(ImportError::Message("the file is empty".to_string()));
    };
    let ini_section = first.len() > 2
        && first.starts_with('[')
        && first.ends_with(']')
        && first[1..first.len() - 1]
            .chars()
            .all(|ch| ch.is_ascii_alphanumeric() || ch == ' ' || ch == '_' || ch == '-');
    if ini_section {
        return Err(ImportError::Message(
            "INI-style presets (for example Peace .peace files) are not supported yet".to_string(),
        ));
    }
    if first.starts_with('{') || first.starts_with('[') {
        let message = if text.contains("neutrafi.profile") {
            "this is a Neutrafi profile, not an EQ file; import it from the profile menu"
        } else {
            "JSON presets (for example from eqMac) are not supported yet"
        };
        return Err(ImportError::Message(message.to_string()));
    }
    if lines.iter().any(|line| {
        line.eq_ignore_ascii_case("filter settings file")
            || line.to_ascii_lowercase().starts_with("room eq v")
    }) {
        return Ok(EqFileFormat::Rew);
    }

    let (mut graphic, mut filters, mut numbered, mut preamp, mut other, mut csv) =
        (false, false, true, false, false, false);
    for line in &lines {
        match line.split_once(':') {
            Some((command, _)) => {
                let command = command.trim().to_ascii_lowercase();
                if command == "graphiceq" {
                    graphic = true;
                } else if command == "filter" || command.starts_with("filter ") {
                    filters = true;
                    numbered &= command != "filter";
                } else if command == "preamp" {
                    preamp = true;
                } else {
                    other = true;
                }
            }
            None => csv |= crate::looks_like_csv_row(line),
        }
    }
    if graphic && !filters && !other {
        Ok(EqFileFormat::GraphicEq)
    } else if filters && numbered && !graphic && !other {
        Ok(EqFileFormat::AutoEq)
    } else if filters || graphic || other {
        Ok(EqFileFormat::Apo)
    } else if csv {
        Ok(EqFileFormat::Csv)
    } else if preamp {
        if nf_apo::parse(text).is_ok_and(|eq| eq.is_flat()) {
            Ok(EqFileFormat::AutoEq)
        } else {
            Err(ImportError::Message(
                "file contains only a Preamp line; expected filters or values".to_string(),
            ))
        }
    } else {
        Err(ImportError::Message(
            "unrecognised file: expected an Equalizer APO, REW, AutoEQ, GraphicEQ or two-column \
             CSV file"
                .to_string(),
        ))
    }
}

/// Parse an EQ file for the import sheet. `source` is the file name (or a
/// label for pasted text); the SHA-256 covers the text exactly as given.
pub fn import_eq_text(text: &str, source: &str) -> Result<EqImport, ImportError> {
    let sha256 = sha256_hex(text.as_bytes());
    let text = nf_apo::strip_mark(text);
    let format = detect_eq_format(text)?;
    let model_name = source
        .rsplit_once('.')
        .map_or(source, |(stem, _)| stem)
        .trim();
    let model_name = if model_name.is_empty() {
        "Imported EQ"
    } else {
        model_name
    };

    let mut graphic_filters = 0;
    let mut format_label = format.label();
    let (eq, filter_lines, point_count, skipped, correction) = if format == EqFileFormat::Csv {
        let Table {
            points, measured, ..
        } = read_table(text)?;
        if measured {
            format_label = "Headphone measurement";
        }
        let curve: Vec<(f32, f32)> = points.iter().map(|point| (point.hz, point.db)).collect();
        let mut eq = flat_eq();
        eq.graphic.bands_db = nf_apo::graphic_bands_from_points(&curve);
        let correction = import_text(text, model_name, source, &sha256);
        (eq, Vec::new(), points.len(), Vec::new(), correction)
    } else {
        let mut report = if format == EqFileFormat::Rew {
            nf_apo::parse_report(&without_rew_header(text))?
        } else {
            nf_apo::parse_report(text)?
        };
        // Our own flat exports hold no filters. A file whose lines were all
        // skipped is not one of them.
        let flat = report.eq.is_flat() && report.skipped.is_empty();
        if report.filter_lines.is_empty() && report.graphic_points == 0 && !flat {
            return Err(ImportError::Message(
                "found no filters or GraphicEQ in this file".to_string(),
            ));
        }
        let correction = if format == EqFileFormat::GraphicEq {
            import_text(text, model_name, source, &sha256)
        } else {
            parametric_correction(&report, model_name, source, &sha256).and_then(|correction| {
                correction
                    .validate()
                    .map(|()| correction)
                    .map_err(Into::into)
            })
        };
        if report.preamp_db != report.eq.preamp_db {
            report.skipped.push(SkippedLine {
                line: report.preamp_line,
                command: "Preamp".to_string(),
                reason: format!(
                    "{} dB is out of range; {} dB is used",
                    format_number(report.preamp_db),
                    format_number(report.eq.preamp_db)
                ),
            });
            report.skipped.sort_by_key(|skip| skip.line);
        }
        // A correction is a list of filters; an EQ has graphic bands as well.
        graphic_filters = report.restore_graphic_bands();
        (
            report.eq,
            report.filter_lines,
            report.graphic_points,
            report.skipped,
            correction,
        )
    };

    let (correction, correction_error) = match correction {
        Ok(correction) => (Some(correction), None),
        Err(error) => (None, Some(error.to_string())),
    };
    Ok(EqImport {
        format,
        format_label: format_label.to_string(),
        sha256,
        over_budget: filter_lines.len() > MAX_PARAMETRIC_BANDS,
        filter_count: filter_lines.len() + graphic_filters,
        point_count,
        max_filters: MAX_PARAMETRIC_BANDS + graphic_filters,
        eq,
        skipped,
        correction,
        correction_error,
    })
}

/// A REW export with its header blanked, so line numbers stay those of the file.
fn without_rew_header(text: &str) -> String {
    let mut in_header = true;
    let mut output = String::with_capacity(text.len());
    for line in text.lines() {
        in_header &= !strip_comment(line)
            .split_once(':')
            .is_some_and(|(command, _)| {
                let command = command.trim().to_ascii_lowercase();
                command == "filter" || command.starts_with("filter ")
            });
        if !in_header {
            output.push_str(line);
        }
        output.push('\n');
    }
    output
}

fn flat_eq() -> GlobalEq {
    let mut eq = GlobalEq::default();
    eq.parametric.bands.clear();
    eq.graphic.bands_db = vec![0.0; nf_eq::GRAPHIC_BAND_COUNT];
    eq
}

/// Formats the Export menu writes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum EqExportFormat {
    Apo,
    AutoEq,
    GraphicEq,
    Csv,
}

/// Write `eq` in `format`.
///
/// AutoEQ ParametricEQ lists the graphic bands as the peaking filters the
/// engine runs (Q 1). GraphicEQ and CSV sample the whole response, preamp
/// included, at 127 log-spaced points. The three single-curve formats have no
/// channels, so an EQ with left- or right-only bands must use Equalizer APO.
pub fn export_eq(eq: &GlobalEq, format: EqExportFormat) -> Result<String, ImportError> {
    if format != EqExportFormat::Apo
        && eq
            .parametric
            .bands
            .iter()
            .any(|band| band.channel != Channel::Both)
    {
        return Err(ImportError::Message(
            "this EQ has left- or right-only bands; export it as Equalizer APO to keep them"
                .to_string(),
        ));
    }
    let mut output = String::new();
    match format {
        EqExportFormat::Apo => output = nf_apo::export(eq),
        EqExportFormat::AutoEq => {
            let _ = writeln!(output, "Preamp: {} dB", format_number(eq.preamp_db));
            let mut number = 0;
            if eq.graphic.enabled {
                for (index, gain) in eq.graphic.bands_db.iter().enumerate() {
                    if gain.abs() > 0.0001 {
                        number += 1;
                        let _ = writeln!(
                            output,
                            "Filter {number}: ON PK Fc {} Hz Gain {} dB Q 1",
                            format_number(nf_eq::GRAPHIC_FREQUENCIES_HZ[index]),
                            format_number(*gain)
                        );
                    }
                }
            }
            if eq.parametric.enabled {
                for band in &eq.parametric.bands {
                    number += 1;
                    let code = match band.kind {
                        FilterKind::LowShelf => "LSC",
                        FilterKind::HighShelf => "HSC",
                        other => other.apo_code(),
                    };
                    let state = if band.enabled { "ON" } else { "OFF" };
                    let _ = write!(
                        output,
                        "Filter {number}: {state} {code} Fc {} Hz",
                        format_number(band.frequency_hz)
                    );
                    if band.kind.uses_gain() {
                        let _ = write!(output, " Gain {} dB", format_number(band.gain_db));
                    }
                    let _ = writeln!(output, " Q {}", format_number(band.q));
                }
            }
        }
        EqExportFormat::GraphicEq | EqExportFormat::Csv => {
            let engine = EqEngine::new(48_000, 2, eq.clone())
                .map_err(|error| ImportError::Message(error.to_string()))?;
            let points: Vec<(f32, f32)> = export_frequencies()
                .into_iter()
                .map(|hz| (hz, engine.response_db(hz)))
                .collect();
            if format == EqExportFormat::GraphicEq {
                let body: Vec<String> = points
                    .iter()
                    .map(|(hz, db)| format!("{hz} {db:.1}"))
                    .collect();
                let _ = writeln!(output, "GraphicEQ: {}", body.join("; "));
            } else {
                output.push_str("frequency,gain\n");
                for (hz, db) in points {
                    let _ = writeln!(output, "{hz},{db:.2}");
                }
            }
        }
    }
    Ok(output)
}

/// 127 log-spaced whole-hertz frequencies from 20 Hz to 20 kHz.
fn export_frequencies() -> Vec<f32> {
    let mut frequencies: Vec<f32> = Vec::with_capacity(127);
    for index in 0..127 {
        let hz = (20.0_f64 * 1_000.0_f64.powf(index as f64 / 126.0)).round() as f32;
        if frequencies.last().is_none_or(|last| hz > *last) {
            frequencies.push(hz);
        }
    }
    frequencies
}

#[cfg(test)]
mod tests {
    use super::*;
    use nf_eq::ParametricBand;
    use nf_profile::HeadphoneCorrectionKind;

    const APO: &str = include_str!("../../../fixtures/global-eq.apo");
    const REW: &str = include_str!("../../../fixtures/eq/rew-filter-settings.txt");
    const PARAMETRIC: &str = include_str!("../../../fixtures/headphones/synthetic-parametric.txt");
    const GRAPHIC: &str = include_str!("../../../fixtures/headphones/synthetic-graphic.txt");
    const GAIN_CSV: &str = include_str!("../../../fixtures/headphones/synthetic-gain.csv");

    fn band(kind: FilterKind, hz: f32, gain: f32, q: f32) -> ParametricBand {
        ParametricBand {
            enabled: true,
            kind,
            frequency_hz: hz,
            gain_db: gain,
            q,
            channel: Channel::Both,
        }
    }

    fn sample_eq() -> GlobalEq {
        let mut eq = flat_eq();
        eq.preamp_db = -3.0;
        eq.graphic.bands_db[5] = 2.0;
        eq.parametric.bands = vec![
            band(FilterKind::LowShelf, 105.0, 4.0, 0.7),
            band(FilterKind::Peaking, 3_000.0, -2.0, 2.0),
            band(FilterKind::HighShelf, 10_000.0, -1.5, 0.7),
        ];
        eq
    }

    fn response(eq: &GlobalEq, hz: f32) -> f32 {
        EqEngine::new(48_000, 2, eq.clone())
            .expect("engine")
            .response_db(hz)
    }

    #[test]
    fn detects_every_format_from_content_alone() {
        let cases = [
            (APO, EqFileFormat::Apo),
            (REW, EqFileFormat::Rew),
            (PARAMETRIC, EqFileFormat::AutoEq),
            (GRAPHIC, EqFileFormat::GraphicEq),
            (GAIN_CSV, EqFileFormat::Csv),
            ("Filter: ON PK Fc 1000 Hz Gain 1 dB Q 1", EqFileFormat::Apo),
            (
                "Channel: L\nFilter 1: ON PK Fc 1000 Hz Q 1",
                EqFileFormat::Apo,
            ),
        ];
        for (text, expected) in cases {
            assert_eq!(detect_eq_format(text).expect("detect"), expected);
        }
    }

    #[test]
    fn json_and_ini_presets_are_detected_and_refused() {
        let error = detect_eq_format("{\"name\": \"Bass\", \"gains\": [1, 2]}").unwrap_err();
        assert!(error.to_string().contains("not supported yet"), "{error}");
        let error = detect_eq_format("[General]\nPreAmp=0\n").unwrap_err();
        assert!(error.to_string().contains("Peace"), "{error}");
        let error =
            detect_eq_format("{\"kind\": \"neutrafi.profile\", \"schemaVersion\": 1}").unwrap_err();
        assert!(error.to_string().contains("profile menu"), "{error}");
        assert!(detect_eq_format("hello there").is_err());
        assert!(detect_eq_format("").is_err());
    }

    #[test]
    fn rew_export_imports_without_its_header() {
        let import = import_eq_text(REW, "Room fix.txt").expect("import");
        assert_eq!(import.format, EqFileFormat::Rew);
        assert_eq!(import.filter_count, 8);
        assert!(import.skipped.is_empty());
        assert!(!import.over_budget);
        assert!(!import.eq.parametric.bands[7].enabled);
        let correction = import.correction.expect("fits the correction caps");
        assert_eq!(correction.model_name, "Room fix");
        assert_eq!(correction.source, "Room fix.txt");
        assert_eq!(correction.bands.len(), 8);
        assert_eq!(import.sha256, sha256_hex(REW.as_bytes()));
    }

    #[test]
    fn apo_import_reports_skipped_lines_and_keeps_filters() {
        let text =
            "Preamp: -4 dB\nInclude: other.txt\nFilter 1: ON LSC Fc 105 Hz Gain 3 dB Q 0.7\n\
                    Convolution: room.wav\nFilter 2: ON PK Fc 1000 Hz Gain -2 dB Q 1\n";
        let import = import_eq_text(text, "Desk speakers.txt").expect("import");
        assert_eq!(import.format, EqFileFormat::Apo);
        assert_eq!(import.filter_count, 2);
        assert_eq!(import.eq.parametric.bands[0].kind, FilterKind::LowShelf);
        let skipped: Vec<usize> = import.skipped.iter().map(|skip| skip.line).collect();
        assert_eq!(skipped, vec![2, 4]);
        assert!(import.correction.is_some());
    }

    #[test]
    fn malformed_lines_fail_with_their_line_number() {
        let error =
            import_eq_text("Preamp: -1 dB\nFilter 1: ON PK Fc x Hz Q 1\n", "a.txt").unwrap_err();
        assert!(error.to_string().contains("line 2"), "{error}");
    }

    #[test]
    fn over_budget_keeps_every_filter_and_says_so() {
        let mut text = String::from("Preamp: -6 dB\n");
        for index in 1..=MAX_PARAMETRIC_BANDS + 2 {
            text.push_str(&format!(
                "Filter {index}: ON PK Fc {} Hz Gain -1 dB Q 1\n",
                100 * index
            ));
        }
        let import = import_eq_text(&text, "big.txt").expect("import");
        assert!(import.over_budget);
        assert_eq!(import.filter_count, MAX_PARAMETRIC_BANDS + 2);
        assert_eq!(import.eq.parametric.bands.len(), MAX_PARAMETRIC_BANDS + 2);
        assert!(import.correction.is_none());
        assert!(import
            .correction_error
            .expect("reason")
            .contains("too many correction bands"));
    }

    #[test]
    fn boosts_past_the_correction_cap_still_import_as_eq() {
        let import =
            import_eq_text("Filter 1: ON PK Fc 100 Hz Gain 21 dB Q 1\n", "bass.txt").expect("eq");
        assert_eq!(import.filter_count, 1);
        assert!(import.correction.is_none());
        assert!(import.correction_error.expect("reason").contains("line 1"));
    }

    #[test]
    fn a_measured_headphone_becomes_the_eq_that_corrects_it() {
        let raw = "frequency,raw\n20,100\n100,100\n300,90\n1000,90\n20000,90\n";
        let import = import_eq_text(raw, "Bass.csv").expect("raw");
        assert_eq!(import.format_label, "Headphone measurement");
        assert!(import.eq.graphic.bands_db[0] < -3.0, "{:?}", import.eq);
        let correction = import.correction.expect("correction");
        assert!(correction.point_response_db(40.0).unwrap() < -5.0);
    }

    #[test]
    fn graphic_and_csv_files_map_onto_the_graphic_bands() {
        let graphic = import_eq_text(GRAPHIC, "AirPods.txt").expect("graphic");
        assert_eq!(graphic.point_count, 11);
        assert_eq!(graphic.filter_count, 0);
        assert!((graphic.eq.preamp_db + 1.5).abs() < 1e-6);
        assert_eq!(
            graphic.correction.expect("correction").kind,
            HeadphoneCorrectionKind::Graphic
        );

        let csv = import_eq_text(GAIN_CSV, "Car.csv").expect("csv");
        assert_eq!(csv.format, EqFileFormat::Csv);
        assert_eq!(csv.format_label, "Frequency / gain table");
        assert!(csv.point_count >= 2);
        assert!(csv.eq.graphic.bands_db.iter().any(|gain| gain.abs() > 0.1));
        assert_eq!(
            csv.correction.expect("correction").kind,
            HeadphoneCorrectionKind::Response
        );
    }

    #[test]
    fn apo_and_autoeq_exports_round_trip_the_curve() {
        let eq = sample_eq();
        for (format, detected) in [
            (EqExportFormat::Apo, EqFileFormat::Apo),
            (EqExportFormat::AutoEq, EqFileFormat::AutoEq),
        ] {
            let text = export_eq(&eq, format).expect("export");
            let import = import_eq_text(&text, "round trip.txt").expect("reimport");
            assert_eq!(import.format, detected, "{text}");
            for hz in [20.0, 60.0, 105.0, 1_000.0, 3_000.0, 10_000.0, 20_000.0] {
                let a = response(&eq, hz);
                let b = response(&import.eq, hz);
                assert!((a - b).abs() < 0.05, "{format:?} {hz} Hz: {a} vs {b}");
            }
        }
        // Our own export comes back as it was, graphic bands and all.
        let text = export_eq(&eq, EqExportFormat::Apo).expect("apo");
        let import = import_eq_text(&text, "round trip.txt").expect("reimport");
        assert_eq!(import.eq, eq);
        assert_eq!((import.filter_count, import.over_budget), (4, false));
        let correction = import.correction.expect("within the caps");
        assert_eq!(correction.bands.len(), 4, "a correction is filters only");

        let autoeq = export_eq(&eq, EqExportFormat::AutoEq).expect("autoeq");
        assert!(autoeq.starts_with("Preamp: -3 dB\nFilter 1: ON PK Fc 1000 Hz Gain 2 dB Q 1\n"));
        assert!(autoeq.contains("Filter 2: ON LSC Fc 105 Hz Gain 4 dB Q 0.7"));
    }

    #[test]
    fn graphic_and_csv_exports_round_trip_the_sampled_response() {
        let eq = sample_eq();
        for (format, detected) in [
            (EqExportFormat::GraphicEq, EqFileFormat::GraphicEq),
            (EqExportFormat::Csv, EqFileFormat::Csv),
        ] {
            let text = export_eq(&eq, format).expect("export");
            let import = import_eq_text(&text, "curve.txt").expect("reimport");
            assert_eq!(import.format, detected);
            assert_eq!(import.point_count, 127);
            for hz in nf_eq::GRAPHIC_FREQUENCIES_HZ {
                let (before, after) = (response(&eq, hz), response(&import.eq, hz));
                assert!(
                    (before - after).abs() < 0.1,
                    "{format:?} {hz} Hz: {before} dB exported, {after} dB imported"
                );
            }
            let correction = import.correction.expect("within the caps");
            for point in &correction.points {
                let expected = response(&eq, point.hz);
                assert!(
                    (point.db - expected).abs() < 0.06,
                    "{format:?} {} Hz: {} vs {expected}",
                    point.hz,
                    point.db
                );
            }
        }
    }

    #[test]
    fn flat_eq_exports_can_be_imported_again() {
        let eq = GlobalEq::default();
        for format in [
            EqExportFormat::Apo,
            EqExportFormat::AutoEq,
            EqExportFormat::GraphicEq,
            EqExportFormat::Csv,
        ] {
            let text = export_eq(&eq, format).expect("export");
            let imported = import_eq_text(&text, "flat.txt")
                .unwrap_or_else(|error| panic!("{format:?} export must import: {error}\n{text}"));
            assert!(imported.eq.is_flat(), "{format:?}");
        }
    }

    #[test]
    fn empty_and_non_eq_text_keep_their_messages() {
        assert_eq!(
            detect_eq_format("").unwrap_err().to_string(),
            "the file is empty"
        );
        assert!(detect_eq_format("hello there")
            .unwrap_err()
            .to_string()
            .starts_with("unrecognised file"));
    }

    #[test]
    fn a_file_with_only_skipped_lines_is_not_a_flat_eq() {
        let text = "Preamp: 0 dB\nConvolution: room.wav\n";
        assert_eq!(
            import_eq_text(text, "room.txt").unwrap_err().to_string(),
            "found no filters or GraphicEQ in this file"
        );
    }

    #[test]
    fn single_curve_exports_refuse_left_or_right_only_bands() {
        let mut eq = sample_eq();
        eq.parametric.bands[1].channel = Channel::Left;
        for format in [
            EqExportFormat::AutoEq,
            EqExportFormat::GraphicEq,
            EqExportFormat::Csv,
        ] {
            let error = export_eq(&eq, format).unwrap_err();
            assert!(error.to_string().contains("Equalizer APO"), "{error}");
        }
        assert!(export_eq(&eq, EqExportFormat::Apo)
            .expect("apo")
            .contains("Channel: L"));
    }

    #[test]
    fn export_frequencies_are_strictly_increasing_and_span_the_band() {
        let frequencies = export_frequencies();
        assert_eq!(frequencies.len(), 127);
        assert_eq!(frequencies[0], 20.0);
        assert_eq!(*frequencies.last().expect("last"), 20_000.0);
        assert!(frequencies.windows(2).all(|pair| pair[1] > pair[0]));
    }
}
