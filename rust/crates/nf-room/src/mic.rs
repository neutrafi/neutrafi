//! Microphone-calibration parsing and canonical application.
//!
//! The canonical rules are:
//!
//! * a REW/UMIK-style file stores the microphone's **actual response**;
//! * Neutrafi stores that response and computes
//!   `correction_db(f) = -(response_db(f) - response_db(1 kHz))`;
//! * a file whose values already are a correction uses
//!   [`MicPolarity::Correction`] and is not negated again;
//! * a file whose header says "inverted" is refused as a response, because
//!   reading a correction as one would double the microphone's error;
//! * `Sens Factor` / `Sensitivity` is absolute-SPL metadata, never a frequency
//!   correction;
//! * there is no extrapolation outside the file's measured range;
//! * non-monotonic, duplicate, NaN or short files are rejected.
//!
//! The parser accepts the de-facto REW text shape: one data point per line,
//! `frequency_Hz response_dB [phase_deg]`, with spaces, tabs or commas between
//! columns. Non-numeric header lines are skipped (and recognised for
//! sensitivity metadata), matching REW's own rule that data lines begin with a
//! number.

use crate::text::{first_number, is_ignorable, split_columns};

/// A point in a microphone response file.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MicPoint {
    /// Frequency in Hz.
    pub hz: f64,
    /// The file's response value in dB.
    pub response_db: f64,
}

/// How to interpret the numeric column of a calibration file.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum MicPolarity {
    /// The values are the microphone's actual response (REW/UMIK default).
    #[default]
    Response,
    /// The values already are a correction, so they are not negated.
    Correction,
}

/// A parsed microphone-calibration profile.
#[derive(Clone, Debug, PartialEq)]
pub struct MicCalibration {
    points: Vec<MicPoint>,
    polarity: MicPolarity,
    sens_factor_db: Option<f64>,
    sensitivity_dbfs_at_94_db: Option<f64>,
    serial: Option<String>,
}

impl MicCalibration {
    /// Parse a two/three-column calibration file, assuming REW/UMIK `response`
    /// polarity.
    pub fn parse(text: &str) -> Result<Self, MicError> {
        Self::parse_with_polarity(text, MicPolarity::Response)
    }

    /// Parse a calibration file with an explicit polarity. Never guess the sign
    /// silently: the caller chooses [`MicPolarity::Correction`] only for files
    /// that explicitly contain corrections.
    pub fn parse_with_polarity(text: &str, polarity: MicPolarity) -> Result<Self, MicError> {
        let mut points: Vec<MicPoint> = Vec::new();
        let mut sens_factor_db = None;
        let mut sensitivity_dbfs_at_94_db = None;
        let mut serial = None;

        for (index, raw_line) in text.lines().enumerate() {
            let line_number = index + 1;
            if polarity == MicPolarity::Response && is_marked_inverted(raw_line) {
                return Err(MicError::line(line_number, INVERTED));
            }
            if is_ignorable(raw_line) {
                continue;
            }
            let fields = split_columns(raw_line);
            if fields.is_empty() {
                continue;
            }
            let parsed_first = fields[0].parse::<f64>().ok();
            let Some(first) = parsed_first.filter(|value| value.is_finite()) else {
                if parsed_first.is_some() {
                    return Err(MicError::line(
                        line_number,
                        "frequency is not a finite number",
                    ));
                }
                // A header, not a data line. Recognise the two known metadata
                // lines; ignore the rest like REW does.
                let lower = raw_line.to_ascii_lowercase();
                if lower.contains("sens factor") {
                    sens_factor_db = first_number(raw_line);
                } else if lower.contains("sensitivity") {
                    sensitivity_dbfs_at_94_db = first_number(raw_line);
                }
                if lower.contains("serno") || lower.contains("serial") {
                    serial = raw_line
                        .split(':')
                        .nth(1)
                        .map(|value| value.trim().trim_matches('"').to_string())
                        .filter(|value| !value.is_empty());
                }
                continue;
            };
            if fields.len() < 2 {
                return Err(MicError::line(
                    line_number,
                    "expected frequency and response columns",
                ));
            }
            let hz = first;
            let response_db = fields[1]
                .parse::<f64>()
                .ok()
                .filter(|value| value.is_finite())
                .ok_or_else(|| MicError::line(line_number, "response is not a finite number"))?;
            if hz <= 0.0 {
                return Err(MicError::line(
                    line_number,
                    "frequency must be greater than 0 Hz",
                ));
            }
            if let Some(previous) = points.last() {
                if hz <= previous.hz {
                    return Err(MicError::line(
                        line_number,
                        format!(
                            "frequencies must be strictly increasing ({} Hz after {} Hz)",
                            hz, previous.hz
                        ),
                    ));
                }
            }
            points.push(MicPoint { hz, response_db });
        }

        if points.len() < 2 {
            return Err(MicError::TooFewPoints(points.len()));
        }
        // Normalisation must not extrapolate: 1 kHz has to be inside the file.
        if points.first().map(|point| point.hz).unwrap_or(0.0) > 1_000.0
            || points.last().map(|point| point.hz).unwrap_or(0.0) < 1_000.0
        {
            return Err(MicError::ReferenceOutOfRange);
        }
        Ok(Self {
            points,
            polarity,
            sens_factor_db,
            sensitivity_dbfs_at_94_db,
            serial,
        })
    }

    /// Points as stored in the file.
    pub fn points(&self) -> &[MicPoint] {
        &self.points
    }

    /// How the numeric column is interpreted.
    pub fn polarity(&self) -> MicPolarity {
        self.polarity
    }

    /// Raw `Sens Factor` value, if the header supplied one. This is vendor
    /// metadata, not a frequency response.
    pub fn sens_factor_db(&self) -> Option<f64> {
        self.sens_factor_db
    }

    /// `Sensitivity` in dBFS at 94 dB SPL, if the header supplied one.
    pub fn sensitivity_dbfs_at_94_db(&self) -> Option<f64> {
        self.sensitivity_dbfs_at_94_db
    }

    /// Serial number parsed from a `SERNO:`/`Serial:` header, if present.
    pub fn serial(&self) -> Option<&str> {
        self.serial.as_deref()
    }

    /// Lowest measured frequency.
    pub fn min_hz(&self) -> f64 {
        self.points.first().map(|point| point.hz).unwrap_or(0.0)
    }

    /// Highest measured frequency.
    pub fn max_hz(&self) -> f64 {
        self.points.last().map(|point| point.hz).unwrap_or(0.0)
    }

    /// Response in dB at `frequency_hz`, log-interpolated inside the measured
    /// range. **No extrapolation**: returns `None` outside `[min_hz, max_hz]`.
    pub fn response_db(&self, frequency_hz: f64) -> Option<f64> {
        interpolate(&self.points, frequency_hz)
    }

    /// Canonical correction in dB at `frequency_hz`, or `None` outside the
    /// measured range.
    ///
    /// For [`MicPolarity::Response`] this is `-(response - response(1 kHz))`;
    /// for [`MicPolarity::Correction`] it is `response - response(1 kHz)`.
    pub fn correction_db(&self, frequency_hz: f64) -> Option<f64> {
        let reference = self.response_db(1_000.0)?;
        let value = self.response_db(frequency_hz)?;
        Some(match self.polarity {
            MicPolarity::Response => reference - value,
            MicPolarity::Correction => value - reference,
        })
    }

    /// Correction at each supplied frequency. Out-of-range points are `None`,
    /// which the caller should render as "no correction", not extrapolate.
    pub fn correction_curve(&self, frequencies_hz: &[f64]) -> Vec<Option<f64>> {
        frequencies_hz
            .iter()
            .map(|hz| self.correction_db(*hz))
            .collect()
    }

    /// Add the correction to a measured response. Points outside the
    /// calibration range are returned unchanged (the caller can compare with
    /// [`MicCalibration::correction_curve`] to warn).
    pub fn apply_correction(
        &self,
        frequencies_hz: &[f64],
        response_db: &[f64],
    ) -> Result<Vec<f64>, MicError> {
        if frequencies_hz.len() != response_db.len() {
            return Err(MicError::MismatchedLengths {
                frequencies: frequencies_hz.len(),
                values: response_db.len(),
            });
        }
        Ok(frequencies_hz
            .iter()
            .zip(response_db.iter())
            .map(|(hz, value)| match self.correction_db(*hz) {
                Some(correction) => value + correction,
                None => *value,
            })
            .collect())
    }
}

const INVERTED: &str = "the file is marked as inverted: its values are a correction, not the \
     microphone's response. Use the file with the measured response, or reverse the sign of every \
     value and delete this line";

/// Whether a line says that the values are inverted, and not that they are not.
fn is_marked_inverted(line: &str) -> bool {
    let line = line.to_ascii_lowercase();
    let words: Vec<&str> = line
        .split(|character: char| !character.is_ascii_alphanumeric())
        .filter(|word| !word.is_empty())
        .collect();
    let word = |index: usize| words.get(index).copied().unwrap_or("");
    (0..words.len()).any(|index| {
        let marked = word(index) == "inverted"
            || (word(index) == "invert" && matches!(word(index + 1), "polarity" | "sign"));
        let denied = index > 0 && matches!(word(index - 1), "not" | "non")
            || matches!(word(index + 1), "no" | "false");
        marked && !denied
    })
}

fn interpolate(points: &[MicPoint], frequency_hz: f64) -> Option<f64> {
    if !frequency_hz.is_finite() || points.len() < 2 {
        return None;
    }
    if frequency_hz < points[0].hz || frequency_hz > points[points.len() - 1].hz {
        return None;
    }
    if let Ok(index) = points.binary_search_by(|probe| {
        probe
            .hz
            .partial_cmp(&frequency_hz)
            .unwrap_or(std::cmp::Ordering::Equal)
    }) {
        return Some(points[index].response_db);
    }
    let upper = points.partition_point(|point| point.hz < frequency_hz);
    if upper == 0 || upper >= points.len() {
        return None;
    }
    let low = points[upper - 1];
    let high = points[upper];
    let span = (high.hz / low.hz).ln();
    if span.abs() < f64::EPSILON {
        return Some(high.response_db);
    }
    let t = (frequency_hz / low.hz).ln() / span;
    Some(low.response_db + (high.response_db - low.response_db) * t)
}

/// Errors from microphone-calibration parsing and application.
#[derive(Clone, Debug, PartialEq, thiserror::Error)]
pub enum MicError {
    #[error("line {line}: {message}")]
    Line { line: usize, message: String },
    #[error("calibration file needs at least 2 data points (got {0})")]
    TooFewPoints(usize),
    #[error("calibration file does not cover the 1 kHz normalisation reference")]
    ReferenceOutOfRange,
    #[error("expected {frequencies} frequencies and {values} response values")]
    MismatchedLengths { frequencies: usize, values: usize },
}

impl MicError {
    fn line(line: usize, message: impl Into<String>) -> Self {
        Self::Line {
            line,
            message: message.into(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::*;
    use nf_test_support::env_cases;
    use proptest::prelude::*;

    const UMIK: &str = include_str!("../../../fixtures/room/mic/synthetic-umik-90.txt");

    #[test]
    fn parses_sens_factor_header_and_normalises_at_one_khz() {
        let calibration = MicCalibration::parse(UMIK).unwrap();
        assert_eq!(calibration.sens_factor_db(), Some(1.2345));
        assert_eq!(calibration.serial(), Some("0000001"));
        assert!((calibration.correction_db(1_000.0).unwrap()).abs() < 1e-12);
        let at_20 = calibration.correction_db(20.0).unwrap();
        let expected = 1.2; // response at 20 Hz is -1.2 dB
        assert!((at_20 - expected).abs() < 1e-9, "got {at_20}");
    }

    #[test]
    fn the_serial_leaves_out_the_quotes_around_the_header() {
        let file = "\"Sens Factor =-1.2dB, SERNO: 0000001\"\n20 0\n20000 1\n";
        let calibration = MicCalibration::parse(file).unwrap();
        assert_eq!(calibration.serial(), Some("0000001"));
        assert_eq!(calibration.sens_factor_db(), Some(-1.2));
    }

    #[test]
    fn sensitivity_header_is_metadata_not_a_frequency_curve() {
        let calibration =
            MicCalibration::parse("Sensitivity -12.34 dBFS\n20 0\n1000 0\n20000 0\n").unwrap();
        assert_eq!(calibration.sensitivity_dbfs_at_94_db(), Some(-12.34));
        assert_eq!(calibration.correction_db(20.0), Some(0.0));
    }

    #[test]
    fn correction_is_inverse_and_does_not_extrapolate() {
        let calibration = MicCalibration::parse(UMIK).unwrap();
        let freqs = [20.0, 100.0, 1_000.0, 10_000.0, 20_000.0];
        let correction = calibration.correction_curve(&freqs);
        assert!(correction.iter().all(Option::is_some));
        let response = [0.0; 5];
        let corrected = calibration.apply_correction(&freqs, &response).unwrap();
        for (value, applied) in corrected.iter().zip(correction.iter()) {
            assert!((value - applied.unwrap()).abs() < 1e-12);
        }
        assert_eq!(calibration.correction_db(10.0), None);
        assert_eq!(calibration.correction_db(30_000.0), None);

        let outside_freqs = [10.0, 30_000.0];
        let outside = calibration
            .apply_correction(&outside_freqs, &[2.0, 3.0])
            .unwrap();
        assert_eq!(outside, vec![2.0, 3.0]);
    }

    #[test]
    fn correction_polarity_is_not_negated_twice() {
        let calibration = MicCalibration::parse_with_polarity(
            "20 1.2\n1000 0\n20000 -0.8\n",
            MicPolarity::Correction,
        )
        .unwrap();
        assert!((calibration.correction_db(20.0).unwrap() - 1.2).abs() < 1e-12);
        assert!((calibration.correction_db(20_000.0).unwrap() + 0.8).abs() < 1e-12);
    }

    #[test]
    fn a_file_marked_inverted_is_refused_with_the_reason() {
        for header in [
            "# Inverted polarity",
            "* Inverted",
            "\"Response, inverted\"",
            "Invert sign: yes",
            "Inverted: yes",
        ] {
            let text = format!("Model: Test\n{header}\n20 1\n1000 0\n20000 2\n");
            match MicCalibration::parse(&text) {
                Err(MicError::Line { line: 2, message }) => {
                    assert!(
                        message.contains("a correction") && message.contains("reverse the sign"),
                        "{message}"
                    );
                }
                other => panic!("{header}: {other:?}"),
            }
            assert!(
                MicCalibration::parse_with_polarity(&text, MicPolarity::Correction).is_ok(),
                "{header}"
            );
        }
        for header in ["# Not inverted", "Inverted: no", "# non-inverted response"] {
            let text = format!("{header}\n20 1\n1000 0\n20000 2\n");
            assert!(MicCalibration::parse(&text).is_ok(), "{header}");
        }
    }

    #[test]
    fn reads_decimal_commas_and_semicolons_as_spreadsheets_write_them() {
        let expected = MicCalibration::parse("20.5 -1.25\n1000 0.5\n20000 3\n").unwrap();
        for text in [
            "20,5\t-1,25\n1000\t0,5\n20000\t3\n",
            "20,5;-1,25;12,0\n1000;0,5;0\n20000;3;0\n",
            "20.5;-1.25\n1000;0.5\n20000;3\n",
            "20.5, -1.25\n1000, 0.5\n20000, 3\n",
        ] {
            let found = MicCalibration::parse(text).unwrap();
            assert_eq!(found.points(), expected.points(), "{text}");
        }
    }

    #[test]
    fn rejects_non_monotonic_duplicate_nan_and_short_files() {
        assert!(MicCalibration::parse("20 0\n10 0\n").is_err());
        assert!(MicCalibration::parse("20 0\n20 1\n").is_err());
        assert!(MicCalibration::parse("20 NaN\n1000 0\n").is_err());
        assert!(MicCalibration::parse("NaN 0\n1000 0\n").is_err());
        assert!(MicCalibration::parse("inf 0\n1000 0\n").is_err());
        assert!(MicCalibration::parse("1000 0\n").is_err());
        assert!(MicCalibration::parse("2000 0\n3000 0\n").is_err());
        assert!(MicCalibration::parse("20\n1000 0\n").is_err());
    }

    proptest! {
        #![proptest_config(ProptestConfig { cases: env_cases(64), ..ProptestConfig::default() })]

        #[test]
        fn arbitrary_calibration_text_never_panics(bytes in prop::collection::vec(any::<u8>(), 0..300)) {
            let text = String::from_utf8_lossy(&bytes);
            let _ = MicCalibration::parse(&text);
            let _ = MicCalibration::parse_with_polarity(&text, MicPolarity::Correction);
        }

        #[test]
        fn mutated_calibration_never_panics(text in mutated_text(UMIK)) {
            let _ = MicCalibration::parse(&text);
            let _ = MicCalibration::parse_with_polarity(&text, MicPolarity::Correction);
        }

        #[test]
        fn generated_files_parse_without_panicking(values in prop::collection::vec(-20.0f64..20.0, 2..20)) {
            let mut text = String::from("Sens Factor =1.5dB, SERNO: 42\n");
            let count = values.len();
            let ratio = (20_000.0_f64 / 20.0).powf(1.0 / (count - 1) as f64);
            let mut hz = 20.0;
            for value in &values {
                text.push_str(&format!("{hz} {value}\n"));
                hz *= ratio;
            }
            let parsed = MicCalibration::parse(&text).unwrap();
            prop_assert!(parsed.correction_db(1_000.0).is_some());
            for hz in [1.0, 20.0, 1_000.0, 20_000.0] {
                if let Some(value) = parsed.correction_db(hz) {
                    prop_assert!(value.is_finite());
                }
            }
        }
    }
}
