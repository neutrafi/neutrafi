use super::*;
use nf_eq::EqEngine;
use nf_test_support::{apply_text_mutation, env_cases, TextMutation};
use proptest::prelude::*;

const APO: &str = include_str!("../../../fixtures/global-eq.apo");
const REW: &str = include_str!("../../../fixtures/eq/rew-filter-settings.txt");

const INSERT_TOKENS: &[&str] = &[
    "NaN",
    "inf",
    "-inf",
    "1e309",
    "999999999999",
    "\n",
    " ",
    ",",
    ";",
    "[",
    "\"",
    "\u{feff}",
];

fn text_mutation() -> impl Strategy<Value = TextMutation> {
    nf_test_support::text_mutation(INSERT_TOKENS)
}

fn mutated_text(sample: &str) -> impl Strategy<Value = String> {
    let sample = sample.to_string();
    prop::collection::vec(text_mutation(), 0..=4).prop_map(move |mutations| {
        mutations.iter().fold(sample.clone(), |text, mutation| {
            apply_text_mutation(text, mutation)
        })
    })
}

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
fn a_preamp_or_graphic_eq_for_one_side_is_skipped_not_applied_to_both() {
    let report = parse_report(
        "Preamp: -2 dB\n\
         Channel: L\n\
         Preamp: -5 dB\n\
         GraphicEQ: 20 6; 20000 6\n\
         Channel: all\n\
         Filter: ON PK Fc 1000 Hz Gain 3 dB Q 1\n",
    )
    .expect("parse");
    assert_eq!(report.eq.preamp_db, -2.0);
    assert_eq!(report.eq.graphic.bands_db, [0.0; GRAPHIC_BAND_COUNT]);
    assert_eq!(report.graphic_points, 0);
    let skipped: Vec<(usize, &str)> = report
        .skipped
        .iter()
        .map(|skip| (skip.line, skip.command.as_str()))
        .collect();
    assert_eq!(skipped, [(3, "Preamp"), (4, "GraphicEQ")]);
}

#[test]
fn a_second_graphic_eq_adds_to_the_first() {
    let eq = parse("GraphicEQ: 20 6; 20000 6\nGraphicEQ: 20 -2; 20000 -2").expect("parse");
    for hz in GRAPHIC_FREQUENCIES_HZ {
        let played = played_db(&eq, hz);
        assert!((played - 4.0).abs() < 0.2, "{hz} Hz plays {played} dB");
    }
}

#[test]
fn channel_numeric_and_all_forms() {
    assert_eq!(parse_channel("1", 1).unwrap(), Channel::Left);
    assert_eq!(parse_channel("2", 1).unwrap(), Channel::Right);
    assert_eq!(parse_channel("L R", 1).unwrap(), Channel::Both);
    assert_eq!(parse_channel("all", 1).unwrap(), Channel::Both);
    assert!(parse_channel("C", 1).is_err());
}

/// What the engine plays at `hz`, with every overlapping band counted.
fn played_db(eq: &GlobalEq, hz: f32) -> f32 {
    nf_eq::EqEngine::new(48_000, 2, eq.clone())
        .expect("engine")
        .response_db(hz)
}

#[test]
fn a_graphic_eq_curve_plays_at_its_own_level() {
    let eq = parse("GraphicEQ: 20 -6; 20000 -6").expect("parse");
    for hz in GRAPHIC_FREQUENCIES_HZ {
        let played = played_db(&eq, hz);
        assert!((played + 6.0).abs() < 0.05, "{hz} Hz plays {played} dB");
    }
}

/// An EQ that fills both halves: ten graphic bands and sixteen filters.
fn full_eq() -> GlobalEq {
    let mut eq = parse("").expect("flat");
    eq.preamp_db = -9.0;
    eq.graphic.bands_db = vec![3.0, 3.0, 0.5, -2.0, -2.0, 1.0, 1.5, 4.0, 6.0, -12.0];
    eq.parametric.bands = (0..MAX_PARAMETRIC_BANDS as u32)
        .map(|index| ParametricBand {
            // The first two sit on graphic centres, one exactly like a graphic band.
            frequency_hz: [1_000.0, 2_000.0]
                .get(index as usize)
                .copied()
                .unwrap_or(40.0 * 1.5_f32.powi(index as i32).round()),
            gain_db: -2.0,
            q: if index == 0 { 1.0 } else { 2.0 },
            ..ParametricBand::default()
        })
        .collect();
    eq
}

#[test]
fn an_export_lists_single_filters_that_add_up_to_the_same_sound() {
    let eq = full_eq();
    let text = export(&eq);
    assert!(!text.contains("GraphicEQ"), "{text}");
    assert!(
        text.contains("Filter: ON PK Fc 31 Hz Gain 3 dB Q 1\n"),
        "{text}"
    );
    // Equalizer APO ignores comments and plays every line it is left with.
    let filters: String = text
        .lines()
        .filter(|line| !line.starts_with('#'))
        .map(|line| format!("{line}\n"))
        .collect();
    let mut played = parse_report(&filters).expect("valid").eq;
    assert_eq!(played.parametric.bands.len(), 26);
    // The engine holds sixteen, so play them in two halves.
    let mut rest = parse("").expect("flat");
    rest.parametric.bands = played.parametric.bands.split_off(MAX_PARAMETRIC_BANDS);
    for step in 0..=60 {
        let hz = 20.0 * 1_000.0_f32.powf(step as f32 / 60.0);
        let both = response(&played, hz) + response(&rest, hz);
        assert!((both - response(&eq, hz)).abs() < 0.01, "{hz} Hz");
    }
}

#[test]
fn our_own_export_gives_the_graphic_bands_back() {
    let eq = full_eq();
    assert_eq!(parse(&export(&eq)).expect("reparse"), eq);

    let mut graphic_only = full_eq();
    graphic_only.parametric.bands.clear();
    let text = export(&graphic_only);
    assert_eq!(parse(&text).expect("reparse"), graphic_only);

    // A line that was edited into another filter is one.
    let edited = text.replace("Fc 31 Hz Gain 3 dB Q 1", "Fc 35 Hz Gain 3 dB Q 1");
    let edited = parse(&edited).expect("edited");
    assert_eq!(edited.graphic.bands_db[0], 0.0);
    assert_eq!(edited.parametric.bands.len(), 1);
    assert_eq!(edited.parametric.bands[0].frequency_hz, 35.0);

    // The same filters in someone else's file stay filters.
    let other = parse("Filter: ON PK Fc 1000 Hz Gain 2 dB Q 1").expect("parse");
    assert_eq!(other.parametric.bands.len(), 1);
}

#[test]
fn graphic_eq_interpolates_log_frequency_and_holds_its_ends() {
    let eq = parse("GraphicEQ: 100 0; 1000 6; 10000 3").expect("parse");
    // 250 and 500 are between 100 and 1000; log interpolation is positive.
    assert!((played_db(&eq, 250.0) - 2.388).abs() < 0.05);
    assert!((played_db(&eq, 500.0) - 4.194).abs() < 0.05);
    // 31 Hz and 16 kHz are outside the supplied range.
    assert!(played_db(&eq, 31.0).abs() < 0.05);
    assert!((played_db(&eq, 16_000.0) - 3.0).abs() < 0.05);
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
fn export_names_every_channel_the_way_equalizer_apo_does() {
    let eq = parse(
        "Channel: L\n\
         Filter: ON PK Fc 1000 Hz Gain 3 dB Q 1\n\
         Channel: all\n\
         Filter: ON PK Fc 2000 Hz Gain -2 dB Q 1\n",
    )
    .expect("parse");
    let text = export(&eq);
    assert!(text.contains("Channel: all\n"), "{text}");
    assert!(!text.contains("Both"), "{text}");
    assert_eq!(parse(&text).expect("reparse"), eq);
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

    let error =
        parse("Filter: ON PK Fc 1000 Hz Gain 1 dB Q 1\nFilter: ON PK Gain 1 dB Q 1").unwrap_err();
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
fn rew_column_spacing_numbering_and_empty_slots_parse() {
    // The filter block of a REW export: padded columns, `Filter  1` and
    // `Filter 10` numbering, `None` for unused slots.
    let fixture = include_str!("../../../fixtures/eq/rew-filter-settings.txt");
    let filters: String = fixture
        .lines()
        .filter(|line| line.starts_with("Filter ") && line.contains(':'))
        .map(|line| format!("{line}\n"))
        .collect();
    let report = parse_report(&filters).expect("REW filters");
    assert!(report.skipped.is_empty());
    assert_eq!(report.eq.parametric.bands.len(), 8);
    assert_eq!(report.filter_lines, (1..=8).collect::<Vec<_>>());
    let first = &report.eq.parametric.bands[0];
    assert_eq!(first.kind, FilterKind::Peaking);
    assert!((first.frequency_hz - 63.0).abs() < 1e-4);
    assert!((first.gain_db + 4.5).abs() < 1e-4);
    assert!((first.q - 3.2).abs() < 1e-4);
    assert_eq!(report.eq.parametric.bands[6].kind, FilterKind::HighShelf);
    assert!(!report.eq.parametric.bands[7].enabled);
    // The strict parser accepts the same block.
    assert_eq!(parse(&filters).expect("strict").parametric.bands.len(), 8);
}

#[test]
fn report_skips_valid_directives_with_line_numbers() {
    let input = "Device: Speakers\n\
                 Preamp: -3 dB\n\
                 Include: other.txt\n\
                 Filter 1: ON PK Fc 1000 Hz Gain -2 dB Q 1\n\
                 Convolution: room.wav\n\
                 VST: plugin.dll\n\
                 Stage: pre-mix\n";
    let report = parse_report(input).expect("report");
    let lines: Vec<(usize, &str)> = report
        .skipped
        .iter()
        .map(|skip| (skip.line, skip.command.as_str()))
        .collect();
    assert_eq!(
        lines,
        vec![
            (1, "Device"),
            (3, "Include"),
            (5, "Convolution"),
            (6, "VST"),
            (7, "Stage")
        ]
    );
    assert_eq!(report.skipped[1].reason, "other files are not read");
    assert_eq!(report.eq.parametric.bands.len(), 1);
    assert!((report.eq.preamp_db + 3.0).abs() < 1e-6);
    // Strict parse still refuses the first skipped line.
    let error = parse(input).unwrap_err();
    assert!(error.to_string().contains("line 1"), "{error}");
}

#[test]
fn report_keeps_malformed_lines_and_conditions_as_errors() {
    let error = parse_report("Include: a.txt\nFilter: ON PK Fc x Hz Gain 1 dB Q 1\n").unwrap_err();
    assert!(error.to_string().contains("line 2"), "{error}");
    let error =
        parse_report("If: sampleRate == 48000\nFilter: ON PK Fc 1000 Hz Q 1\n").unwrap_err();
    assert!(error.to_string().contains("line 1"), "{error}");
    assert!(error.to_string().contains("not supported"), "{error}");
    assert!(parse_report("Bogus: 1").is_err());
}

#[test]
fn report_keeps_every_filter_past_the_budget() {
    let mut text = String::new();
    for index in 0..MAX_PARAMETRIC_BANDS + 2 {
        text.push_str(&format!(
            "Filter: ON PK Fc {} Hz Gain 1 dB Q 1\n",
            100 + index
        ));
    }
    let report = parse_report(&text).expect("report");
    assert_eq!(report.eq.parametric.bands.len(), MAX_PARAMETRIC_BANDS + 2);
    assert!(report.over_budget());
    let error = parse(&text).unwrap_err();
    assert!(
        error
            .to_string()
            .contains(&format!("line {}", MAX_PARAMETRIC_BANDS + 1)),
        "{error}"
    );
}

#[test]
fn graphic_eq_accepts_autoeq_sized_point_lists() {
    let points: Vec<String> = (0..127)
        .map(|index| format!("{} -1.0", 20 + index * 150))
        .collect();
    let report = parse_report(&format!("GraphicEQ: {}", points.join("; "))).expect("graphic");
    assert_eq!(report.graphic_points, 127);
    assert!((played_db(&report.eq, 1_000.0) + 1.0).abs() < 0.05);
}

#[test]
fn empty_output_is_flat() {
    let eq = parse("# nothing\n\n").expect("parse");
    assert!(eq.is_flat());
    assert!(export(&eq).contains("Flat"));
}

proptest! {
    #![proptest_config(ProptestConfig { cases: env_cases(64), ..ProptestConfig::default() })]

    #[test]
    fn parse_never_panics_on_arbitrary_text(bytes in prop::collection::vec(any::<u8>(), 0..256)) {
        let text = String::from_utf8_lossy(&bytes);
        let _ = parse(&text);
        let _ = parse_report(&text);
    }

    #[test]
    fn parse_never_panics_on_mutated_apo(text in mutated_text(APO)) {
        let _ = parse(&text);
        let _ = parse_report(&text);
    }

    #[test]
    fn parse_never_panics_on_mutated_rew(text in mutated_text(REW)) {
        let _ = parse(&text);
        let _ = parse_report(&text);
    }
}
