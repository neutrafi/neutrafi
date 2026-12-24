//! Equalizer APO import and export through the public API: every skip
//! reason, the error line numbers for bad values, unit and channel handling,
//! GraphicEQ point limits and sampling, and the number formatter.

use nf_apo::{export, format_number, graphic_bands_from_points, parse, parse_report, ApoError};
use nf_eq::{Channel, FilterKind, GlobalEq, ParametricBand, MAX_PARAMETRIC_BANDS};

/// Line number and message of a line-level error.
fn line_error(result: Result<impl std::fmt::Debug, ApoError>) -> (usize, String) {
    match result {
        Err(ApoError::Line { line, message }) => (line, message),
        other => (0, format!("expected a line error, got {other:?}")),
    }
}

fn filter(kind_line: &str) -> String {
    format!("Filter 1: ON {kind_line}\n")
}

#[test]
fn every_skippable_directive_is_reported_with_its_reason() {
    let cases: &[(&str, &str)] = &[
        ("Include: other.txt", "other files are not read"),
        ("Convolution: room.wav", "convolution is not supported"),
        ("VST: plugin.dll", "VST plug-ins are not supported"),
        (
            "Device: Speakers",
            "device selection is ignored; the filters apply to every output",
        ),
        ("Stage: pre-mix", "stage selection is ignored"),
        ("Delay: 10 ms", "delay is not supported"),
        ("Copy: L=R", "channel copy and mixing are not supported"),
        (
            "LoudnessCorrection: on",
            "loudness correction is not supported",
        ),
    ];
    for (line, reason) in cases {
        let report = parse_report(&format!("Preamp: -1 dB\n{line}\n")).expect("report");
        assert_eq!(report.skipped.len(), 1, "{line}");
        assert_eq!(report.skipped[0].line, 2, "{line}");
        assert_eq!(report.skipped[0].reason, *reason, "{line}");
        // Skipped directives are errors in the strict parser.
        assert!(parse(&format!("{line}\n")).is_err(), "{line}");
    }
}

#[test]
fn strict_parse_reports_the_earlier_of_a_skip_or_an_over_budget_filter() {
    let filters: String = (0..=MAX_PARAMETRIC_BANDS)
        .map(|index| format!("Filter {}: ON PK Fc 1000 Hz Gain 1 dB Q 1\n", index + 1))
        .collect();

    // Skip on line 1 comes before the band overflow on line 2 and up.
    let skip_first = format!("Delay: 5 ms\n{filters}");
    assert_eq!(
        line_error(parse(&skip_first)),
        (
            1,
            "unsupported Equalizer APO command `Delay`: delay is not supported".to_string()
        )
    );

    // Overflow on line 1 comes before the skip on the last line.
    let overflow_first = format!("{filters}Delay: 5 ms\n");
    let (line, message) = line_error(parse(&overflow_first));
    assert_eq!(line, MAX_PARAMETRIC_BANDS + 1);
    assert_eq!(
        message,
        format!("too many parametric bands; maximum is {MAX_PARAMETRIC_BANDS}")
    );
}

#[test]
fn bad_preamp_values_name_the_line() {
    let (line, message) = line_error(parse_report("Preamp: loud dB\n"));
    assert_eq!(line, 1);
    assert!(message.starts_with("invalid Preamp: "), "{message}");

    let (_, message) = line_error(parse_report("Preamp: -3dbv\n"));
    assert_eq!(message, "invalid Preamp: unsupported unit `dbv`");

    let (_, message) = line_error(parse_report(&format!("Preamp: 1{}\n", "0".repeat(40))));
    assert_eq!(message, "invalid Preamp: value must be finite");

    let (_, message) = line_error(parse_report("Preamp:\n"));
    assert_eq!(message, "invalid Preamp: missing value");

    // Two lines run together: the filter must not vanish behind a valid preamp.
    let (_, message) = line_error(parse_report(
        "Preamp: 0 dBFilter 1: ON PK Fc 1000 Hz Gain -12 dB Q 1\n",
    ));
    assert_eq!(message, "invalid Preamp: unsupported unit `dbfilter`");
    let (_, message) = line_error(parse_report("Preamp: -3 dB extra\n"));
    assert_eq!(
        message,
        "invalid Preamp: unexpected `extra` after the value"
    );
    let report = parse_report("Preamp: -3.5 dB\nPreamp: -1dB\nPreamp: 2\n").expect("report");
    assert_eq!(report.eq.preamp_db, -2.5);
}

#[test]
fn preamp_lines_accumulate_and_clamp_to_the_engine_range() {
    let report = parse_report("Preamp: 20 dB\nPreamp: 20 dB\n").expect("report");
    assert_eq!(report.eq.preamp_db, 24.0);
    let report = parse_report("Preamp: -30\n").expect("report");
    assert_eq!(report.eq.preamp_db, -24.0);
    // Only the sum of the lines is held in range, not each step on the way.
    let report = parse_report("Preamp: -20\nPreamp: -20\nPreamp: 30\n").expect("report");
    assert_eq!(report.eq.preamp_db, -10.0);
}

#[test]
fn unsupported_and_block_filter_types_are_errors() {
    let (line, message) = line_error(parse_report(&filter("MODAL Fc 100 Hz")));
    assert_eq!(line, 1);
    assert_eq!(
        message,
        "filter type `MODAL` is not supported in this build"
    );

    // A shelf given by its slope is not the shelf the engine runs.
    let (_, message) = line_error(parse_report(&filter("LSC 12 dB Fc 100 Hz Gain 3 dB")));
    assert_eq!(message, "unexpected filter parameter `12`");

    let (_, message) = line_error(parse_report(&filter("XYZ Fc 100 Hz")));
    assert_eq!(message, "unknown filter type `XYZ`");
}

#[test]
fn filter_gain_beyond_the_cap_is_rejected_for_every_kind() {
    let (line, message) = line_error(parse_report("Filter 1: ON PK Fc 1000 Hz Gain 25 dB\n"));
    assert_eq!(line, 1);
    assert_eq!(message, "gain must be within ±24 dB");

    // The engine model validates the gain of every filter kind, so a
    // low-pass with an out-of-range Gain token is still refused on its line.
    let (line, message) = line_error(parse_report(
        "Filter 1: ON LP Fc 1000 Hz Gain 40 dB Q 0.7\n",
    ));
    assert_eq!(line, 1);
    assert_eq!(message, "parametric band 0 has an invalid gain 40 dB");
}

#[test]
fn bandwidth_must_convert_to_a_usable_q() {
    let (_, message) = line_error(parse_report(
        "Filter 1: ON PK Fc 1000 Hz Gain 3 dB BW Oct 0\n",
    ));
    assert_eq!(message, "BW must be positive");

    let (_, message) = line_error(parse_report(
        "Filter 1: ON PK Fc 1000 Hz Gain 3 dB BW Oct 1000000\n",
    ));
    assert_eq!(message, "BW produced an invalid Q");
}

#[test]
fn default_q_depends_on_the_filter_type() {
    let input = "Filter 1: ON PK Fc 100 Hz Gain 1 dB\n\
                 Filter 2: ON BP Fc 200 Hz\n\
                 Filter 3: ON AP Fc 300 Hz\n\
                 Filter 4: ON LS Fc 400 Hz Gain 1 dB\n";
    let eq = parse(input).expect("parse");
    let qs: Vec<f32> = eq.parametric.bands.iter().map(|band| band.q).collect();
    assert_eq!(qs, vec![1.0, 1.0, 1.0, 0.707]);
}

#[test]
fn unit_and_channel_tokens_are_read() {
    let eq = parse("Filter 1: ON PK Fc 2.5 kHz Gain -3 dB Q 2\n").expect("khz");
    assert_eq!(eq.parametric.bands[0].frequency_hz, 2_500.0);

    let eq = parse("Filter 1: ON PK Fc 100 Hz Gain 2 dB Q 1.5\n").expect("hz");
    assert_eq!(eq.parametric.bands[0].q, 1.5);

    let (_, message) = line_error(parse_report("Filter 1: ON PK Fc 100 Furlongs Gain 2 dB\n"));
    assert_eq!(message, "unexpected filter parameter `Furlongs`");

    let (_, message) = line_error(parse_report("Filter 1: ON PK Fc 100furlongs Gain 2 dB\n"));
    assert_eq!(message, "unsupported unit `furlongs`");
}

#[test]
fn channel_lines_select_the_channel_for_following_filters() {
    let input = "Channel: L\nFilter 1: ON PK Fc 100 Hz Gain 1 dB\n\
                 Channel: 2\nFilter 2: ON PK Fc 200 Hz Gain 1 dB\n\
                 Channel: left right\nFilter 3: ON PK Fc 300 Hz Gain 1 dB\n";
    let eq = parse(input).expect("channels");
    let channels: Vec<Channel> = eq
        .parametric
        .bands
        .iter()
        .map(|band| band.channel)
        .collect();
    assert_eq!(channels, vec![Channel::Left, Channel::Right, Channel::Both]);

    let (_, message) = line_error(parse_report("Channel:\n"));
    assert_eq!(message, "Channel requires a channel");

    let (_, message) = line_error(parse_report("Channel: centre\n"));
    assert_eq!(
        message,
        "channel `centre` is not supported in this stereo build"
    );
}

#[test]
fn graphic_eq_points_are_checked_and_sorted() {
    let (line, message) = line_error(parse_report("GraphicEQ: 0 3; 1000 1\n"));
    assert_eq!(line, 1);
    assert_eq!(message, "GraphicEQ frequency must be positive");

    let (_, message) = line_error(parse_report("GraphicEQ: 1000 1\n"));
    assert_eq!(message, "GraphicEQ requires at least two points");

    let (_, message) = line_error(parse_report("GraphicEQ: 1000\n"));
    assert_eq!(message, "GraphicEQ points must be `<frequency> <gain>`");

    // A missing semicolon must not lose the point after it.
    for text in ["100 3 200 4; 1000 0", "100 Hz 3 dB 4; 1000 0"] {
        let (line, message) = line_error(parse_report(&format!("GraphicEQ: {text}\n")));
        assert_eq!(line, 1);
        assert_eq!(message, "GraphicEQ points must be `<frequency> <gain>`");
    }
    assert!(parse("GraphicEQ: 100 Hz 3 dB; 1kHz 0dB\n").is_ok());

    let too_many: String = (0..=nf_apo::MAX_GRAPHIC_POINTS)
        .map(|index| format!("{} 0; ", 20 + index))
        .collect();
    let (_, message) = line_error(parse_report(&format!("GraphicEQ: {too_many}")));
    assert_eq!(
        message,
        format!(
            "GraphicEQ supports at most {} points",
            nf_apo::MAX_GRAPHIC_POINTS
        )
    );

    // Unsorted points still produce a curve that follows the frequencies.
    let eq = parse("GraphicEQ: 16000 -2; 31 2; 1000 0\n").expect("unsorted");
    assert!(eq.graphic.bands_db[0] > 1.0);
    assert!(eq.graphic.bands_db[9] < -1.0);
}

/// What the engine plays at `hz`, with every overlapping band counted.
fn played_db(eq: &GlobalEq, hz: f32) -> f32 {
    nf_eq::EqEngine::new(48_000, 2, eq.clone())
        .expect("engine")
        .response_db(hz)
}

#[test]
fn graphic_points_are_clamped_to_the_graphic_gain_limit() {
    let eq = parse("GraphicEQ: 31 40; 16000 -40\n").expect("clamped");
    assert!((played_db(&eq, 31.0) - 12.0).abs() < 0.05);
    assert!((played_db(&eq, 16_000.0) + 12.0).abs() < 0.05);
    assert!(eq.graphic.bands_db.iter().all(|gain| gain.abs() <= 12.0));
}

#[test]
fn graphic_band_sampling_holds_the_ends_of_the_curve_and_is_log_inside() {
    assert_eq!(graphic_bands_from_points(&[]), vec![0.0; 10]);

    let points = [(100.0_f32, 0.0_f32), (10_000.0, 6.0)];
    let mut eq = GlobalEq::default();
    eq.graphic.bands_db = graphic_bands_from_points(&points);
    // 31 and 62 Hz are below the curve, 16 kHz is above: each plays the level
    // of the nearest end, as in Equalizer APO. 1 kHz is the log midpoint of
    // 100 Hz..10 kHz: halfway between 0 and 6.
    for (hz, expected) in [(31.0, 0.0), (62.0, 0.0), (16_000.0, 6.0), (1_000.0, 3.0)] {
        let played = played_db(&eq, hz);
        assert!((played - expected).abs() < 0.05, "{hz} Hz: {played}");
    }

    // The usual label of the lowest band, just above ours at 31 Hz.
    let eq = parse("GraphicEQ: 31.5 6; 63 6; 125 6; 250 0; 16000 0\n").expect("parse");
    let played = played_db(&eq, 31.0);
    assert!((played - 6.0).abs() < 0.05, "31 Hz: {played}");
}

#[test]
fn export_writes_channel_labels_and_disabled_filters() {
    let mut eq = GlobalEq::default();
    eq.parametric.bands = vec![
        ParametricBand {
            enabled: true,
            kind: FilterKind::Peaking,
            frequency_hz: 100.0,
            gain_db: 1.0,
            q: 1.0,
            channel: Channel::Left,
        },
        ParametricBand {
            enabled: true,
            kind: FilterKind::Peaking,
            frequency_hz: 200.0,
            gain_db: 2.0,
            q: 1.0,
            channel: Channel::Right,
        },
        ParametricBand {
            enabled: false,
            kind: FilterKind::HighPass,
            frequency_hz: 30.0,
            gain_db: 0.0,
            q: 0.707,
            channel: Channel::Both,
        },
    ];
    let text = export(&eq);
    assert!(text.contains("Channel: L\n"), "{text}");
    assert!(text.contains("Channel: R\n"), "{text}");
    assert!(text.contains("Channel: all\n"), "{text}");
    assert!(text.contains("Filter: OFF HP Fc 30 Hz Q 0.707\n"), "{text}");
    // Filter types without gain do not print a Gain token.
    assert!(!text.contains("HP Fc 30 Hz Gain"), "{text}");
}

#[test]
fn export_of_a_flat_eq_is_a_comment_and_round_trips() {
    assert_eq!(export(&GlobalEq::default()), "# Flat / no active EQ\n");

    let input = "Preamp: -4 dB\nChannel: R\nFilter 1: ON LS Fc 105 Hz Gain 4.5 dB Q 0.7\n";
    let first = parse(input).expect("parse");
    let second = parse(&export(&first)).expect("export parses");
    assert_eq!(first.parametric.bands, second.parametric.bands);
    assert_eq!(first.preamp_db, second.preamp_db);
}

#[test]
fn numbers_round_to_three_decimals_without_trailing_zeros() {
    assert_eq!(format_number(1.5), "1.5");
    assert_eq!(format_number(2.0), "2");
    assert_eq!(format_number(0.0004), "0");
    assert_eq!(format_number(-0.0001), "0");
    assert_eq!(format_number(-3.25), "-3.25");
    assert_eq!(format_number(1.23456), "1.235");
}

#[test]
fn a_keyword_with_no_value_after_it_is_a_line_error() {
    let (line, message) = line_error(parse_report("Filter 1: ON PK Fc\n"));
    assert_eq!(line, 1);
    assert_eq!(message, "missing numeric value");
}

#[test]
fn filter_state_must_be_on_or_off() {
    let (line, message) = line_error(parse_report("Filter 1: MAYBE PK Fc 1000 Hz Gain 1 dB\n"));
    assert_eq!(line, 1);
    assert_eq!(message, "expected ON or OFF, got `maybe`");
}

const SHELVES: &str = "Preamp: -3 dB\nFilter 1: ON LS Fc 105 Hz Gain 4 dB Q 0.7\n\
                       Filter 2: ON HS Fc 9000 Hz Gain -2 dB Q 0.7\n";

#[test]
fn both_names_of_a_shelf_are_read() {
    let aliases = SHELVES.replace("LS", "LSC").replace("HS", "hsc");
    assert_eq!(
        parse(&aliases).expect("LSC and HSC"),
        parse(SHELVES).expect("LS and HS")
    );
}

#[test]
fn a_byte_order_mark_is_no_part_of_the_first_command() {
    assert_eq!(
        parse(&format!("\u{feff}{SHELVES}")).expect("with a mark"),
        parse(SHELVES).expect("without")
    );
}
