//! Custom room target curves: parse REW house curves and CSV files, interpolate,
//! and export back to REW text. Curves are normalised to 0 dB at 1 kHz like
//! every other target in this crate.

use serde::{Deserialize, Serialize};

/// Most points a custom curve may hold.
pub const MAX_CUSTOM_POINTS: usize = 512;
/// Lowest accepted frequency in Hz.
pub const CUSTOM_MIN_HZ: f64 = 10.0;
/// Highest accepted frequency in Hz.
pub const CUSTOM_MAX_HZ: f64 = 24_000.0;
/// Largest accepted absolute gain in dB, before and after normalising.
pub const CUSTOM_MAX_ABS_DB: f64 = 30.0;

/// One point of a custom curve.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CurvePoint {
    /// Frequency in Hz.
    pub hz: f64,
    /// Gain in dB.
    pub db: f64,
}

/// A validated custom target curve, 0 dB at 1 kHz.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CustomCurve {
    /// Points at strictly increasing frequencies.
    pub points: Vec<CurvePoint>,
}

/// Errors from parsing or validating a custom curve.
#[derive(Debug, Clone, PartialEq, thiserror::Error)]
pub enum CurveFileError {
    #[error("line {line} is not a frequency and gain pair: {text:?}")]
    Line { line: usize, text: String },
    #[error("a custom curve needs at least 2 points (got {0})")]
    TooFewPoints(usize),
    #[error("a custom curve may have at most {MAX_CUSTOM_POINTS} points (got {0})")]
    TooManyPoints(usize),
    #[error("frequency {0} Hz appears twice")]
    DuplicateFrequency(f64),
    #[error("point ({hz} Hz, {db} dB) is outside 10 Hz-24 kHz or ±30 dB")]
    OutOfRange { hz: f64, db: f64 },
}

impl CustomCurve {
    /// Sort, check and normalise points so the curve reads 0 dB at 1 kHz.
    pub fn new(mut points: Vec<CurvePoint>) -> Result<Self, CurveFileError> {
        if points.len() < 2 {
            return Err(CurveFileError::TooFewPoints(points.len()));
        }
        if points.len() > MAX_CUSTOM_POINTS {
            return Err(CurveFileError::TooManyPoints(points.len()));
        }
        for point in &points {
            check_point(*point)?;
        }
        points.sort_by(|a, b| a.hz.total_cmp(&b.hz));
        for pair in points.windows(2) {
            if pair[1].hz == pair[0].hz {
                return Err(CurveFileError::DuplicateFrequency(pair[0].hz));
            }
        }
        let unnormalised = Self { points };
        let offset = unnormalised.response_db(1_000.0);
        let points: Vec<CurvePoint> = unnormalised
            .points
            .iter()
            .map(|point| CurvePoint {
                hz: point.hz,
                db: point.db - offset,
            })
            .collect();
        let curve = Self { points };
        curve.validate()?;
        Ok(curve)
    }

    /// Check point count, ranges and strictly increasing frequencies. Use it on
    /// a curve that came from storage rather than from [`CustomCurve::new`].
    pub fn validate(&self) -> Result<(), CurveFileError> {
        if self.points.len() < 2 {
            return Err(CurveFileError::TooFewPoints(self.points.len()));
        }
        if self.points.len() > MAX_CUSTOM_POINTS {
            return Err(CurveFileError::TooManyPoints(self.points.len()));
        }
        for point in &self.points {
            check_point(*point)?;
        }
        for pair in self.points.windows(2) {
            if pair[1].hz <= pair[0].hz {
                return Err(CurveFileError::DuplicateFrequency(pair[1].hz));
            }
        }
        Ok(())
    }

    /// Gain at `frequency_hz`: linear on a log-frequency axis between points,
    /// flat beyond the first and last point.
    pub fn response_db(&self, frequency_hz: f64) -> f64 {
        let (Some(first), Some(last)) = (self.points.first(), self.points.last()) else {
            return 0.0;
        };
        if frequency_hz <= first.hz {
            return first.db;
        }
        if frequency_hz >= last.hz {
            return last.db;
        }
        for pair in self.points.windows(2) {
            let (low, high) = (pair[0], pair[1]);
            if frequency_hz <= high.hz {
                let t = (frequency_hz / low.hz).ln() / (high.hz / low.hz).ln();
                return low.db + t * (high.db - low.db);
            }
        }
        last.db
    }

    /// REW-compatible text: a comment line, then `frequency gain` per line.
    pub fn to_rew_text(&self) -> String {
        let mut text = String::from("* Neutrafi custom target, 0 dB at 1 kHz\n");
        for point in &self.points {
            text.push_str(&format!("{:.3} {:.3}\n", point.hz, point.db));
        }
        text
    }
}

fn check_point(point: CurvePoint) -> Result<(), CurveFileError> {
    let valid = point.hz.is_finite()
        && point.db.is_finite()
        && (CUSTOM_MIN_HZ..=CUSTOM_MAX_HZ).contains(&point.hz)
        && point.db.abs() <= CUSTOM_MAX_ABS_DB;
    if valid {
        Ok(())
    } else {
        Err(CurveFileError::OutOfRange {
            hz: point.hz,
            db: point.db,
        })
    }
}

fn is_comment(line: &str) -> bool {
    ["*", "#", ";", "//", "\""]
        .iter()
        .any(|prefix| line.starts_with(prefix))
}

/// Split a line into fields. A line with `;` is a European CSV row, so `;`
/// separates fields and `,` is the decimal mark. Otherwise commas, tabs and
/// spaces all separate fields.
fn fields(line: &str) -> Vec<String> {
    if line.contains(';') {
        line.split(';')
            .map(|field| field.trim().replace(',', "."))
            .filter(|field| !field.is_empty())
            .collect()
    } else {
        line.split(|c: char| c == ',' || c.is_whitespace())
            .map(str::trim)
            .filter(|field| !field.is_empty())
            .map(str::to_string)
            .collect()
    }
}

fn pair(line: &str) -> Option<CurvePoint> {
    let fields = fields(line);
    if fields.len() < 2 {
        return None;
    }
    let hz = fields[0].parse::<f64>().ok()?;
    let db = fields[1].parse::<f64>().ok()?;
    Some(CurvePoint { hz, db })
}

/// Parse a REW house curve or CSV file. Blank lines and lines starting with
/// `*`, `#`, `;`, `//` or `"` are skipped. One header line is allowed before
/// the first data line. Extra columns are ignored.
pub fn parse_curve_text(text: &str) -> Result<CustomCurve, CurveFileError> {
    let mut points = Vec::new();
    let mut header_seen = false;
    for (index, raw) in text.lines().enumerate() {
        let line = raw.trim().trim_start_matches('\u{feff}');
        if line.is_empty() || is_comment(line) {
            continue;
        }
        match pair(line) {
            Some(point) => {
                if points.len() == MAX_CUSTOM_POINTS {
                    return Err(CurveFileError::TooManyPoints(MAX_CUSTOM_POINTS + 1));
                }
                points.push(point);
            }
            None if points.is_empty() && !header_seen => header_seen = true,
            None => {
                return Err(CurveFileError::Line {
                    line: index + 1,
                    text: line.chars().take(80).collect(),
                })
            }
        }
    }
    CustomCurve::new(points)
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    fn close(a: f64, b: f64) -> bool {
        (a - b).abs() < 1e-9
    }

    #[test]
    fn parses_a_rew_house_curve() {
        let curve =
            parse_curve_text("* House curve\n* made in REW\n20 6\n100 4\n1000 0\n20000 -3\n")
                .expect("curve");
        assert_eq!(curve.points.len(), 4);
        assert!(close(curve.response_db(1_000.0), 0.0));
        assert!(close(curve.response_db(20.0), 6.0));
        assert!(close(curve.response_db(20_000.0), -3.0));
    }

    #[test]
    fn parses_csv_with_a_header_and_normalises_at_1_khz() {
        let curve = parse_curve_text("Frequency,Gain\n20,8\n1000,2\n").expect("curve");
        assert!(close(curve.response_db(20.0), 6.0));
        assert!(close(curve.response_db(1_000.0), 0.0));
    }

    #[test]
    fn parses_semicolons_with_decimal_commas() {
        let curve = parse_curve_text("20;1,5\n1000;0,5\n").expect("curve");
        assert!(close(curve.response_db(20.0), 1.0));
    }

    #[test]
    fn ignores_a_phase_column_and_tabs() {
        let curve = parse_curve_text("20\t3\t45\n1000\t0\t0\n").expect("curve");
        assert!(close(curve.response_db(20.0), 3.0));
    }

    #[test]
    fn sorts_unsorted_points() {
        let curve = parse_curve_text("1000 0\n20 6\n").expect("curve");
        assert_eq!(curve.points[0].hz, 20.0);
    }

    #[test]
    fn rejects_bad_input() {
        assert_eq!(
            parse_curve_text("20 6\n1000 0\n1000 1\n"),
            Err(CurveFileError::DuplicateFrequency(1_000.0))
        );
        assert_eq!(
            parse_curve_text("20 6\n1000 0\nnot a number\n"),
            Err(CurveFileError::Line {
                line: 3,
                text: "not a number".to_string()
            })
        );
        assert!(matches!(
            parse_curve_text("5 0\n1000 0\n"),
            Err(CurveFileError::OutOfRange { .. })
        ));
        assert!(matches!(
            parse_curve_text("20 31\n1000 0\n"),
            Err(CurveFileError::OutOfRange { .. })
        ));
        assert_eq!(
            parse_curve_text("1000 0\n"),
            Err(CurveFileError::TooFewPoints(1))
        );
        assert_eq!(parse_curve_text(""), Err(CurveFileError::TooFewPoints(0)));
        let many: String = (0..=MAX_CUSTOM_POINTS)
            .map(|index| format!("{} 0\n", 20.0 + index as f64))
            .collect();
        assert!(matches!(
            parse_curve_text(&many),
            Err(CurveFileError::TooManyPoints(_))
        ));
    }

    #[test]
    fn interpolates_on_a_log_axis_and_holds_the_ends() {
        let curve = parse_curve_text("100 4\n1000 0\n").expect("curve");
        assert!((curve.response_db(10f64.powf(2.5)) - 2.0).abs() < 1e-9);
        assert!(close(curve.response_db(20.0), 4.0));
        assert!(close(curve.response_db(20_000.0), 0.0));
    }

    #[test]
    fn normalises_to_the_nearest_end_when_1_khz_is_outside() {
        let curve = parse_curve_text("2000 3\n10000 1\n").expect("curve");
        assert!(close(curve.response_db(2_000.0), 0.0));
        assert!(close(curve.response_db(10_000.0), -2.0));
    }

    #[test]
    fn export_round_trips() {
        let curve = parse_curve_text("20 6\n100 4.25\n1000 0\n20000 -3.5\n").expect("curve");
        let text = curve.to_rew_text();
        assert!(text.starts_with('*'));
        let again = parse_curve_text(&text).expect("again");
        assert_eq!(again.points.len(), curve.points.len());
        for (a, b) in again.points.iter().zip(curve.points.iter()) {
            assert!((a.hz - b.hz).abs() < 1e-3);
            assert!((a.db - b.db).abs() < 1e-3);
        }
    }

    #[test]
    fn stored_curves_are_validated() {
        let curve = CustomCurve {
            points: vec![
                CurvePoint {
                    hz: 1_000.0,
                    db: 0.0,
                },
                CurvePoint { hz: 100.0, db: 3.0 },
            ],
        };
        assert!(curve.validate().is_err());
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

    fn env_cases(default: u32) -> u32 {
        std::env::var("PROPTEST_CASES")
            .ok()
            .and_then(|value| value.parse().ok())
            .unwrap_or(default)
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

    const HOUSE_CURVE: &str = "* House curve\n* made in REW\n20 6\n100 4\n1000 0\n20000 -3\n";
    const CSV_CURVE: &str = "Frequency,Gain\n20,8\n1000,2\n20000,-4\n";
    const SEMICOLON_CURVE: &str = "20;1,5\n1000;0,5\n";

    proptest! {
        #![proptest_config(ProptestConfig { cases: env_cases(64), ..ProptestConfig::default() })]

        #[test]
        fn parser_never_panics(text in "\\PC{0,400}") {
            let _ = parse_curve_text(&text);
        }

        #[test]
        fn parser_never_panics_on_arbitrary_bytes(bytes in prop::collection::vec(any::<u8>(), 0..400)) {
            let text = String::from_utf8_lossy(&bytes);
            let _ = parse_curve_text(&text);
        }

        #[test]
        fn parser_never_panics_on_mutated_rew_curve(text in mutated_text(HOUSE_CURVE)) {
            let _ = parse_curve_text(&text);
        }

        #[test]
        fn parser_never_panics_on_mutated_csv_curve(text in mutated_text(CSV_CURVE)) {
            let _ = parse_curve_text(&text);
        }

        #[test]
        fn parser_never_panics_on_mutated_semicolon_curve(text in mutated_text(SEMICOLON_CURVE)) {
            let _ = parse_curve_text(&text);
        }

        #[test]
        fn parsed_curves_are_valid(lines in proptest::collection::vec((10.0f64..24_000.0, -20.0f64..20.0), 2..40)) {
            let text: String = lines.iter().map(|(hz, db)| format!("{hz} {db}\n")).collect();
            if let Ok(curve) = parse_curve_text(&text) {
                prop_assert!(curve.validate().is_ok());
                prop_assert!(curve.response_db(1_000.0).abs() < 1e-9);
            }
        }
    }
}
