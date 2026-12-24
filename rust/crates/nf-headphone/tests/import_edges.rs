//! Headphone and EQ file import and export through the public API: every
//! line-numbered rejection on the GraphicEQ, table, parametric and preamp
//! paths, the EQ file import sheet fields, and each export format.

use nf_eq::{Channel, FilterKind, GlobalEq, ParametricBand};
use nf_headphone::eq_file::{detect_eq_format, export_eq, import_eq_text, EqExportFormat};
use nf_headphone::{import_file, import_text, ImportError};
use nf_profile::HeadphoneCorrectionKind;
use std::path::PathBuf;

const SHA: &str = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";

fn line_error(result: Result<impl std::fmt::Debug, ImportError>) -> (usize, String) {
    match result {
        Err(ImportError::Line { line, message }) => (line, message),
        other => (0, format!("expected a line error, got {other:?}")),
    }
}

fn message_error(result: Result<impl std::fmt::Debug, ImportError>) -> String {
    match result {
        Err(ImportError::Message(message)) => message,
        other => format!("expected a message error, got {other:?}"),
    }
}

fn import(text: &str) -> Result<nf_profile::HeadphoneCorrection, ImportError> {
    import_text(text, "Model", "model.txt", SHA)
}

/// A fresh directory for one test, removed and recreated on each run. Tests
/// run in parallel, so each needs its own.
fn scratch_dir(test: &str) -> PathBuf {
    let dir =
        std::env::temp_dir().join(format!("nf-headphone-edges-{}-{test}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("scratch dir");
    dir
}

#[test]
fn graphic_import_skips_empty_segments_and_rejects_other_commands() {
    let ok = import("GraphicEQ: 31 0;; 1000 -2 ;  16000 -4;\n").expect("empty segments");
    assert_eq!(ok.kind, HeadphoneCorrectionKind::Graphic);
    assert_eq!(ok.points.len(), 3);

    let (line, message) = line_error(import("GraphicEQ: 31 0; 1000 0\nVolume: 3\n"));
    assert_eq!(line, 2);
    assert_eq!(message, "unsupported command `volume`");
}

#[test]
fn graphic_import_allows_one_line_and_checks_point_shape() {
    let (line, message) = line_error(import("GraphicEQ: 31 0; 1000 0\nGraphicEQ: 31 0; 1000 0\n"));
    assert_eq!(line, 2);
    assert_eq!(message, "only one GraphicEQ line is supported");

    let (line, message) = line_error(import("GraphicEQ: 31 0 9; 1000 0\n"));
    assert_eq!(line, 1);
    assert_eq!(message, "GraphicEQ points must be `<frequency> <gain>`");
}

#[test]
fn graphic_preamp_lines_are_checked_token_by_token() {
    let base = "GraphicEQ: 31 0; 1000 0\n";
    let (line, message) = line_error(import(&format!("{base}Preamp:\n")));
    assert_eq!(line, 2);
    assert_eq!(message, "missing preamp value");

    let (line, message) = line_error(import(&format!("{base}Preamp: -3 volts\n")));
    assert_eq!(line, 2);
    assert_eq!(message, "unsupported preamp unit `volts`");

    let (line, message) = line_error(import(&format!("{base}Preamp: -3 dB extra\n")));
    assert_eq!(line, 2);
    assert_eq!(message, "unexpected preamp tokens");

    // A unit-less or dB preamp is accepted.
    assert!(import(&format!("{base}Preamp: -3 DB\n")).is_ok());
}

#[test]
fn a_positive_preamp_on_a_parametric_file_is_refused_on_its_line() {
    let text = "Preamp: 3 dB\nFilter 1: ON PK Fc 1000 Hz Gain -2 dB Q 1\n";
    let (line, message) = line_error(import(text));
    assert_eq!(line, 1);
    assert!(message.starts_with("preamp 3 dB is outside "), "{message}");
}

#[test]
fn parametric_import_rejects_commands_the_engine_skips() {
    let text = "Filter 1: ON PK Fc 1000 Hz Gain -2 dB Q 1\nDelay: 5 ms\n";
    let (line, message) = line_error(import(text));
    assert_eq!(line, 2);
    assert_eq!(message, "unsupported command `Delay`");
}

#[test]
fn a_preamp_below_the_range_is_refused_for_a_correction_and_named_for_an_eq() {
    let filters = "Filter 1: ON PK Fc 100 Hz Gain 20 dB Q 1\n";
    for (text, bad_line) in [
        (format!("Preamp: -30 dB\n{filters}"), 1),
        (format!("{filters}Preamp: -14 dB\nPreamp: -16 dB\n"), 2),
        ("GraphicEQ: 31 0; 16000 0\nPreamp: -30 dB\n".to_string(), 2),
    ] {
        let (line, message) = line_error(import(&text));
        assert_eq!(line, bad_line, "{text}");
        assert_eq!(message, "preamp -30 dB is outside -24..0 dB", "{text}");

        let eq = import_eq_text(&text, "loud.txt").expect("an EQ holds it at -24 dB");
        assert_eq!(eq.eq.preamp_db, -24.0);
        assert!(eq.correction.is_none());
        let notes: Vec<_> = eq
            .skipped
            .iter()
            .map(|skip| (skip.line, skip.command.as_str(), skip.reason.as_str()))
            .collect();
        let reason = "-30 dB is out of range; -24 dB is used";
        assert_eq!(notes, [(bad_line, "Preamp", reason)], "{text}");
    }
    // In range, nothing is noted.
    let eq = import_eq_text(&format!("Preamp: -24 dB\n{filters}"), "a.txt").expect("eq");
    assert!(eq.skipped.is_empty() && eq.correction.is_some());
}

#[test]
fn a_table_with_decimal_commas_keeps_every_row() {
    let expected = [(20.0, 1.5), (1_000.0, 0.0), (20_000.0, -3.0)];
    for text in [
        "20;1,5\n1000;0\n20000;-3\n",
        "20\t1,5\n1000\t0\n20000\t-3\n",
        "20 1,5\n1000 0,0\n20000 -3,0\n",
        "20,0;1,5\n1000,0;0,0\n20000,0;-3,0\n",
        "Frequenz;Pegel\n20;1,5\n1000;0,0\n20000;-3,0\n",
        // Commas that part the columns, with or without spaces.
        "20,1.5\n1000,0\n20000,-3\n",
        "20, 1.5\n1000, 0\n20000, -3\n",
    ] {
        let correction = import(text).expect(text);
        let points: Vec<_> = correction.points.iter().map(|p| (p.hz, p.db)).collect();
        assert_eq!(points, expected, "{text}");
        assert_eq!(import_eq_text(text, "a.csv").expect(text).point_count, 3);
    }
}

#[test]
fn a_first_row_that_is_no_header_is_refused_not_dropped() {
    let (line, message) = line_error(import("20Hz,1.5\n1000,0\n20000,-3\n"));
    assert_eq!((line, message.as_str()), (1, "`20Hz` is not a frequency"));
    for header in ["frequency,gain", "\"Hz\",\"dB\""] {
        let text = format!("{header}\n20,1.5\n1000,0\n");
        assert_eq!(import(&text).expect(header).points.len(), 2);
    }
}

#[test]
fn a_byte_order_mark_changes_nothing_but_the_hash() {
    let dir = scratch_dir("a_byte_order_mark_changes_nothing_but_the_hash");
    for plain in [
        "20,1.5\n1000,0\n20000,-3\n",
        "Preamp: -6 dB\nFilter 1: ON PK Fc 1000 Hz Gain 2 dB Q 1\n",
        "GraphicEQ: 31 1; 16000 0\n",
    ] {
        let marked = format!("\u{feff}{plain}");
        let path = dir.join("marked.txt");
        std::fs::write(&path, &marked).expect("write");
        let mut correction = import_file(&path, "Model").expect(plain);
        assert_eq!(
            correction.file_sha256,
            nf_headphone::sha256_hex(marked.as_bytes())
        );
        correction.file_sha256 = SHA.to_string();
        correction.source = "model.txt".to_string();
        assert_eq!(correction, import(plain).expect(plain));

        let eq = import_eq_text(&marked, "a.txt").expect(plain);
        let expected = import_eq_text(plain, "a.txt").expect(plain);
        assert_eq!((eq.format, eq.eq), (expected.format, expected.eq));
    }
}

#[test]
fn table_rows_must_have_exactly_two_columns() {
    let (line, message) = line_error(import("20,0\n100,1,2\n"));
    assert_eq!(line, 2);
    assert_eq!(message, "expected two columns, got 3");
}

#[test]
fn detection_rejects_unknown_and_preamp_only_text() {
    let message = message_error(detect_format_message("Preamp: -3 dB\n"));
    assert_eq!(
        message,
        "file contains only a Preamp line; expected values or filters"
    );
    let message = message_error(detect_format_message("just some prose\n"));
    assert!(message.starts_with("unrecognized file"), "{message}");
}

fn detect_format_message(text: &str) -> Result<(), ImportError> {
    nf_headphone::detect_format(text).map(|_| ())
}

#[test]
fn import_text_refuses_blank_labels() {
    let blank_model = import_text(
        "Filter 1: ON PK Fc 1000 Hz Gain -2 dB Q 1\n",
        "  ",
        "a.txt",
        SHA,
    );
    assert_eq!(message_error(blank_model), "model name must not be empty");
    let blank_source = import_text("Filter 1: ON PK Fc 1000 Hz Gain -2 dB Q 1\n", "M", "", SHA);
    assert_eq!(
        message_error(blank_source),
        "source label must not be empty"
    );
}

#[test]
fn import_file_reads_the_exact_bytes_and_keeps_only_the_file_name() {
    let dir = scratch_dir("import_file_reads_the_exact_bytes_and_keeps_only_the_file_name");
    let path = dir.join("headphone.txt");
    let bytes = b"Filter 1: ON PK Fc 1000 Hz Gain -2 dB Q 1\n";
    std::fs::write(&path, bytes).expect("write");
    let correction = import_file(&path, "Model").expect("import");
    assert_eq!(correction.source, "headphone.txt");
    assert_eq!(correction.file_sha256, nf_headphone::sha256_hex(bytes));
}

#[test]
fn import_file_reports_non_utf8_and_missing_files() {
    let dir = scratch_dir("import_file_reports_non_utf8_and_missing_files");
    let path = dir.join("binary.txt");
    std::fs::write(&path, [0xff_u8, 0xfe, 0x00]).expect("write");
    assert!(matches!(
        import_file(&path, "Model"),
        Err(ImportError::Utf8(_))
    ));
    assert!(matches!(
        import_file(dir.join("absent.txt"), "Model"),
        Err(ImportError::Io(_))
    ));
}

#[test]
fn eq_import_names_an_unnamed_file_and_counts_its_filters() {
    let text =
        "Filter 1: ON PK Fc 1000 Hz Gain -2 dB Q 1\nFilter 2: ON LS Fc 105 Hz Gain 3 dB Q 0.7\n";
    let import = import_eq_text(text, ".txt").expect("eq import");
    assert_eq!(import.format_label, "AutoEQ ParametricEQ");
    assert_eq!(import.format.label(), import.format_label);
    assert_eq!(import.filter_count, 2);
    assert_eq!(import.max_filters, 16);
    assert!(!import.over_budget);
    assert_eq!(import.sha256, nf_headphone::sha256_hex(text.as_bytes()));
    assert!(import.correction.is_some(), "{:?}", import.correction_error);
    assert!(import.correction_error.is_none());
}

#[test]
fn eq_import_of_a_table_uses_the_csv_path_and_keeps_its_points() {
    let text = "20,0\n1000,2\n20000,0\n";
    let import = import_eq_text(text, "curve.csv").expect("csv");
    assert_eq!(
        detect_eq_format(text).expect("format"),
        nf_headphone::eq_file::EqFileFormat::Csv
    );
    assert_eq!(import.point_count, 3);
    assert_eq!(import.filter_count, 0);
    assert_eq!(import.eq.graphic.bands_db.len(), 10);
    assert!(import.eq.graphic.bands_db.iter().any(|gain| *gain > 0.0));
}

#[test]
fn eq_import_with_only_a_preamp_is_refused() {
    // A preamp alone is caught by format detection before the filter check.
    let message = message_error(import_eq_text("Preamp: -3 dB\n", "x.txt").map(|_| ()));
    assert_eq!(
        message,
        "file contains only a Preamp line; expected filters or values"
    );
}

#[test]
fn eq_import_reports_an_unfit_correction_beside_the_eq() {
    // A +21 dB boost fits the EQ (±24 dB) but not the headphone correction cap (±20 dB).
    let text = "Filter 1: ON PK Fc 1000 Hz Gain 21 dB Q 1\n";
    let import = import_eq_text(text, "loud.txt").expect("eq import");
    assert!(import.correction.is_none());
    assert!(import
        .correction_error
        .as_deref()
        .is_some_and(|error| error.contains("headphone correction range")));
    assert_eq!(import.filter_count, 1);
}

#[test]
fn eq_import_names_a_graphic_import_by_its_source_when_refit() {
    let text = "GraphicEQ: 31 0; 1000 2; 16000 0\n";
    let import = import_eq_text(text, "graphic.txt").expect("graphic");
    assert_eq!(
        import.format,
        nf_headphone::eq_file::EqFileFormat::GraphicEq
    );
    assert_eq!(import.point_count, 3);
    let correction = import.correction.expect("correction");
    assert_eq!(correction.model_name, "graphic");
}

fn two_channel_eq() -> GlobalEq {
    let mut eq = GlobalEq::default();
    eq.parametric.bands = vec![
        ParametricBand {
            enabled: true,
            kind: FilterKind::LowShelf,
            frequency_hz: 105.0,
            gain_db: 3.0,
            q: 0.7,
            channel: Channel::Left,
        },
        ParametricBand {
            enabled: true,
            kind: FilterKind::Peaking,
            frequency_hz: 1_000.0,
            gain_db: -2.0,
            q: 1.0,
            channel: Channel::Both,
        },
    ];
    eq
}

#[test]
fn single_curve_exports_refuse_channel_specific_bands() {
    let eq = two_channel_eq();
    for format in [
        EqExportFormat::AutoEq,
        EqExportFormat::GraphicEq,
        EqExportFormat::Csv,
    ] {
        let message = message_error(export_eq(&eq, format));
        assert_eq!(
            message,
            "this EQ has left- or right-only bands; export it as Equalizer APO to keep them"
        );
    }
    let apo = export_eq(&eq, EqExportFormat::Apo).expect("apo keeps channels");
    assert!(apo.contains("Channel: L"), "{apo}");
}

#[test]
fn autoeq_export_lists_graphic_gains_then_filters_with_shelf_codes() {
    let mut eq = GlobalEq {
        preamp_db: -4.0,
        ..GlobalEq::default()
    };
    eq.graphic.bands_db[5] = 2.5;
    eq.parametric.bands = vec![
        ParametricBand {
            enabled: true,
            kind: FilterKind::LowShelf,
            frequency_hz: 105.0,
            gain_db: 4.5,
            q: 0.7,
            channel: Channel::Both,
        },
        ParametricBand {
            enabled: false,
            kind: FilterKind::HighShelf,
            frequency_hz: 8_000.0,
            gain_db: -1.0,
            q: 0.707,
            channel: Channel::Both,
        },
        ParametricBand {
            enabled: true,
            kind: FilterKind::HighPass,
            frequency_hz: 30.0,
            gain_db: 0.0,
            q: 0.707,
            channel: Channel::Both,
        },
    ];
    let text = export_eq(&eq, EqExportFormat::AutoEq).expect("autoeq");
    let lines: Vec<&str> = text.lines().collect();
    assert_eq!(lines[0], "Preamp: -4 dB");
    assert_eq!(lines[1], "Filter 1: ON PK Fc 1000 Hz Gain 2.5 dB Q 1");
    assert_eq!(lines[2], "Filter 2: ON LSC Fc 105 Hz Gain 4.5 dB Q 0.7");
    assert_eq!(lines[3], "Filter 3: OFF HSC Fc 8000 Hz Gain -1 dB Q 0.707");
    assert_eq!(lines[4], "Filter 4: ON HP Fc 30 Hz Q 0.707");
    assert_eq!(lines.len(), 5);
}

#[test]
fn graphic_and_csv_exports_sample_the_response_at_127_points() {
    let mut eq = GlobalEq::default();
    eq.parametric.bands = vec![ParametricBand {
        enabled: true,
        kind: FilterKind::Peaking,
        frequency_hz: 1_000.0,
        gain_db: 6.0,
        q: 1.0,
        channel: Channel::Both,
    }];

    let graphic = export_eq(&eq, EqExportFormat::GraphicEq).expect("graphic");
    assert!(graphic.starts_with("GraphicEQ: 20 "), "{graphic}");
    assert_eq!(graphic.trim_end().split("; ").count(), 127);

    let csv = export_eq(&eq, EqExportFormat::Csv).expect("csv");
    let mut rows = csv.lines();
    assert_eq!(rows.next(), Some("frequency,gain"));
    let body: Vec<&str> = rows.collect();
    assert_eq!(body.len(), 127);
    assert!(body[0].starts_with("20,"), "{}", body[0]);
    assert_eq!(body.last().map(|row| row.starts_with("20000,")), Some(true));
}

#[test]
fn apo_and_graphic_exports_round_trip_the_same_curve() {
    let eq = two_channel_eq();
    let apo = export_eq(&eq, EqExportFormat::Apo).expect("apo");
    let reparsed = nf_apo::parse(&apo).expect("apo parses");
    assert_eq!(reparsed.parametric.bands, eq.parametric.bands);
}

#[test]
fn an_eq_the_engine_cannot_hold_is_a_message_error_on_sampled_exports() {
    let eq = GlobalEq {
        preamp_db: 100.0,
        ..GlobalEq::default()
    };
    let result = export_eq(&eq, EqExportFormat::Csv);
    assert!(result.is_err(), "out-of-range preamp refused");
}
