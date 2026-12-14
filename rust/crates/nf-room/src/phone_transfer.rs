//! Phone mic calibration against a calibrated reference mic (transfer
//! calibration, `the microphone calibration notes` Strategy C).
//!
//! The person records the same sweep with the reference mic and then with the
//! phone at the same spot, a few times. The room is common to both, so the
//! difference of the two responses is the phone mic's own response. The result
//! is written as an ordinary mic calibration file for that one phone; nothing
//! here builds or serves a database of phones (positioning rule R6).

use crate::analysis::{
    detect_direct, fractional_octave_smoothing, frequency_dependent_window, log_frequencies,
    magnitude_spectrum, AnalysisError,
};
use crate::mic::MicCalibration;

/// Lowest frequency of the result, in Hz.
pub const TRANSFER_MIN_HZ: f64 = 20.0;
/// Highest frequency of the result, in Hz.
pub const TRANSFER_MAX_HZ: f64 = 20_000.0;
/// Log-spaced points of the result (about 1/24 octave).
pub const TRANSFER_POINTS: usize = 241;
/// The result is 0 dB here.
pub const NORMALIZE_HZ: f64 = 1_000.0;
/// Fewest and most sweep pairs accepted.
pub const MIN_TAKES: usize = 2;
pub const MAX_TAKES: usize = 8;
/// Band where spread and repeatability are judged, in Hz.
pub const CHECK_BAND_HZ: (f64, f64) = (100.0, 5_000.0);
/// Window length in cycles of each frequency (frequency-dependent window).
const WINDOW_CYCLES: f64 = 8.0;
/// Smoothing, as the octave fraction denominator (1/6 octave).
const SMOOTHING_FRACTION: f64 = 6.0;

/// One reference recording and one phone recording at the same spot.
#[derive(Clone, Copy, Debug)]
pub struct TransferTake<'a> {
    pub reference_ir: &'a [f64],
    pub phone_ir: &'a [f64],
}

/// The phone mic's response and how consistent the takes were.
#[derive(Clone, Debug, PartialEq)]
pub struct PhoneTransfer {
    /// (frequency Hz, response dB), 0 dB at 1 kHz, `TRANSFER_POINTS` long.
    pub points: Vec<(f64, f64)>,
    /// Largest spread (max − min) of the per-take differences inside
    /// `CHECK_BAND_HZ`, in dB. Large values mean the phone or the mic moved.
    pub spread_db: f64,
    /// Largest difference between consecutive reference takes inside
    /// `CHECK_BAND_HZ`, in dB. Large values mean the room or the level changed.
    pub repeat_db: f64,
    /// Number of take pairs averaged.
    pub takes: usize,
}

#[derive(Debug, thiserror::Error)]
pub enum TransferError {
    #[error("use between {MIN_TAKES} and {MAX_TAKES} take pairs (got {0})")]
    TakeCount(usize),
    #[error("take {take}: the {which} recording has no clear direct sound")]
    Silent { take: usize, which: &'static str },
    #[error(transparent)]
    Analysis(#[from] AnalysisError),
}

/// Smoothed magnitude (dB) of `ir` at `frequencies`.
fn smoothed_curve(
    ir: &[f64],
    sample_rate: u32,
    frequencies: &[f64],
) -> Result<Option<Vec<f64>>, TransferError> {
    let Some(direct) = detect_direct(ir) else {
        return Ok(None);
    };
    let windowed = frequency_dependent_window(ir, sample_rate, direct.onset_index, WINDOW_CYCLES)?;
    let spectrum = magnitude_spectrum(&windowed, sample_rate)?;
    let raw: Vec<f64> = frequencies
        .iter()
        .map(|&hz| spectrum.at(hz).unwrap_or(-200.0))
        .collect();
    Ok(Some(fractional_octave_smoothing(
        frequencies,
        &raw,
        SMOOTHING_FRACTION,
    )?))
}

/// Linear interpolation of `values` (on the log grid `frequencies`) at `hz`.
fn value_at(frequencies: &[f64], values: &[f64], hz: f64) -> f64 {
    // frequencies are strictly increasing; clamp outside.
    if hz <= frequencies[0] {
        return values[0];
    }
    for i in 1..frequencies.len() {
        if hz <= frequencies[i] {
            let span = (frequencies[i] / frequencies[i - 1]).ln();
            let t = if span > 0.0 {
                (hz / frequencies[i - 1]).ln() / span
            } else {
                0.0
            };
            return values[i - 1] + t * (values[i] - values[i - 1]);
        }
    }
    values[values.len() - 1]
}

fn in_check_band(hz: f64) -> bool {
    hz >= CHECK_BAND_HZ.0 && hz <= CHECK_BAND_HZ.1
}

/// The phone mic's response from `takes`. `reference_mic` is the reference
/// mic's calibration; `None` treats the reference as flat.
pub fn phone_transfer(
    takes: &[TransferTake<'_>],
    reference_sample_rate: u32,
    phone_sample_rate: u32,
    reference_mic: Option<&MicCalibration>,
) -> Result<PhoneTransfer, TransferError> {
    if takes.len() < MIN_TAKES || takes.len() > MAX_TAKES {
        return Err(TransferError::TakeCount(takes.len()));
    }
    let frequencies = log_frequencies(TRANSFER_MIN_HZ, TRANSFER_MAX_HZ, TRANSFER_POINTS);
    // Reference mic correction, 0 outside the file's range.
    let correction: Vec<f64> = frequencies
        .iter()
        .map(|&hz| {
            reference_mic
                .and_then(|mic| mic.correction_db(hz))
                .unwrap_or(0.0)
        })
        .collect();
    let mut differences: Vec<Vec<f64>> = Vec::with_capacity(takes.len());
    let mut references: Vec<Vec<f64>> = Vec::with_capacity(takes.len());
    for (index, take) in takes.iter().enumerate() {
        let reference = smoothed_curve(take.reference_ir, reference_sample_rate, &frequencies)?
            .ok_or(TransferError::Silent {
                take: index + 1,
                which: "reference",
            })?;
        let phone = smoothed_curve(take.phone_ir, phone_sample_rate, &frequencies)?.ok_or(
            TransferError::Silent {
                take: index + 1,
                which: "phone",
            },
        )?;
        // True sound pressure = what the reference measured + its correction.
        let difference: Vec<f64> = phone
            .iter()
            .zip(&reference)
            .zip(&correction)
            .map(|((p, r), c)| p - (r + c))
            .collect();
        differences.push(difference);
        references.push(reference);
    }
    let count = differences.len() as f64;
    let mean: Vec<f64> = (0..frequencies.len())
        .map(|i| differences.iter().map(|d| d[i]).sum::<f64>() / count)
        .collect();
    let at_normalize = value_at(&frequencies, &mean, NORMALIZE_HZ);
    let points: Vec<(f64, f64)> = frequencies
        .iter()
        .zip(&mean)
        .map(|(&hz, &db)| (hz, db - at_normalize))
        .collect();
    let mut spread_db: f64 = 0.0;
    for (i, &hz) in frequencies.iter().enumerate() {
        if !in_check_band(hz) {
            continue;
        }
        let (low, high) = differences
            .iter()
            .fold((f64::INFINITY, f64::NEG_INFINITY), |(lo, hi), d| {
                (lo.min(d[i]), hi.max(d[i]))
            });
        spread_db = spread_db.max(high - low);
    }
    let mut repeat_db: f64 = 0.0;
    for pair in references.windows(2) {
        for (i, &hz) in frequencies.iter().enumerate() {
            if in_check_band(hz) {
                repeat_db = repeat_db.max((pair[1][i] - pair[0][i]).abs());
            }
        }
    }
    Ok(PhoneTransfer {
        points,
        spread_db,
        repeat_db,
        takes: takes.len(),
    })
}

/// The result as a mic calibration text file (frequency and response in dB
/// per line) that `MicCalibration::parse` reads. `phone_name` goes into a
/// comment line; line breaks in it are replaced by spaces.
pub fn phone_mic_file_text(phone_name: &str, transfer: &PhoneTransfer) -> String {
    let name: String = phone_name
        .chars()
        .map(|c| if c == '\n' || c == '\r' { ' ' } else { c })
        .collect();
    let mut text = String::new();
    text.push_str("* Neutrafi phone mic calibration\n");
    text.push_str(&format!("* Phone: {}\n", name.trim()));
    text.push_str(&format!(
        "* Method: transfer against a calibrated reference mic, {} takes\n",
        transfer.takes
    ));
    for (hz, db) in &transfer.points {
        text.push_str(&format!("{hz:.2} {db:.2}\n"));
    }
    text
}

#[cfg(test)]
mod tests {
    use super::*;

    const LEN: usize = 8192;
    const AT: usize = 200;
    const SAMPLE_RATE: u32 = 48_000;

    /// An impulse response: all zeros, `1.0` at `at`.
    fn impulse(len: usize, at: usize) -> Vec<f64> {
        let mut ir = vec![0.0; len];
        ir[at] = 1.0;
        ir
    }

    /// Plain FIR convolution of `ir` with `taps`, truncated to `ir.len()`.
    fn fir(ir: &[f64], taps: &[f64]) -> Vec<f64> {
        let mut out = vec![0.0; ir.len()];
        for n in 0..ir.len() {
            for (k, &tap) in taps.iter().enumerate() {
                if n >= k {
                    out[n] += tap * ir[n - k];
                }
            }
        }
        out
    }

    fn response_at(t: &PhoneTransfer, hz: f64) -> f64 {
        let f: Vec<f64> = t.points.iter().map(|p| p.0).collect();
        let v: Vec<f64> = t.points.iter().map(|p| p.1).collect();
        value_at(&f, &v, hz)
    }

    #[test]
    fn identical_mics_give_a_flat_response() {
        let reference = impulse(LEN, AT);
        let mut phone = reference.clone();
        for sample in &mut phone {
            *sample *= 0.5;
        }
        let takes = vec![
            TransferTake {
                reference_ir: &reference,
                phone_ir: &phone,
            },
            TransferTake {
                reference_ir: &reference,
                phone_ir: &phone,
            },
            TransferTake {
                reference_ir: &reference,
                phone_ir: &phone,
            },
        ];
        let t = phone_transfer(&takes, SAMPLE_RATE, SAMPLE_RATE, None).unwrap();
        assert_eq!(t.points.len(), TRANSFER_POINTS);
        for hz in [100.0, 500.0, 1_000.0, 2_000.0, 5_000.0] {
            assert!(response_at(&t, hz).abs() < 0.2, "at {hz} Hz");
        }
        assert!(t.spread_db < 0.05, "spread {}", t.spread_db);
        assert!(t.repeat_db < 0.05, "repeat {}", t.repeat_db);
        assert_eq!(t.takes, 3);
    }

    /// The magnitude of `[1.0, 0.5]` at `f`.
    fn filtered_magnitude(f: f64) -> f64 {
        (1.25 + (2.0 * std::f64::consts::PI * f / f64::from(SAMPLE_RATE)).cos()).sqrt()
    }

    #[test]
    fn a_known_phone_filter_is_recovered() {
        let reference = impulse(LEN, AT);
        let phone = fir(&reference, &[1.0, 0.5]);
        let takes = vec![
            TransferTake {
                reference_ir: &reference,
                phone_ir: &phone,
            },
            TransferTake {
                reference_ir: &reference,
                phone_ir: &phone,
            },
        ];
        let t = phone_transfer(&takes, SAMPLE_RATE, SAMPLE_RATE, None).unwrap();
        let expected = |hz: f64| {
            20.0 * filtered_magnitude(hz).log10() - 20.0 * filtered_magnitude(1_000.0).log10()
        };
        for hz in [200.0, 1_000.0, 3_000.0, 8_000.0, 12_000.0] {
            let error = response_at(&t, hz) - expected(hz);
            assert!(error.abs() < 0.3, "at {hz} Hz: error {error}");
        }
    }

    #[test]
    fn the_reference_mic_file_is_applied() {
        let mic = MicCalibration::parse("20 0\n1000 0\n2000 3\n20000 3\n").unwrap();
        let ir = impulse(LEN, AT);
        let takes = vec![
            TransferTake {
                reference_ir: &ir,
                phone_ir: &ir,
            },
            TransferTake {
                reference_ir: &ir,
                phone_ir: &ir,
            },
        ];
        let t = phone_transfer(&takes, SAMPLE_RATE, SAMPLE_RATE, Some(&mic)).unwrap();
        let at_5k = response_at(&t, 5_000.0);
        let at_500 = response_at(&t, 500.0);
        assert!((at_5k - 3.0).abs() < 0.3, "at 5 kHz: {at_5k}");
        assert!(at_500.abs() < 0.3, "at 500 Hz: {at_500}");
    }

    #[test]
    fn repeatability_reports_a_changed_reference() {
        let reference_1 = impulse(LEN, AT);
        let mut reference_2 = reference_1.clone();
        for sample in &mut reference_2 {
            *sample *= 0.9;
        }
        let phone = impulse(LEN, AT);
        let takes = vec![
            TransferTake {
                reference_ir: &reference_1,
                phone_ir: &phone,
            },
            TransferTake {
                reference_ir: &reference_2,
                phone_ir: &phone,
            },
        ];
        let t = phone_transfer(&takes, SAMPLE_RATE, SAMPLE_RATE, None).unwrap();
        assert!((t.repeat_db - 0.915).abs() < 0.1, "repeat {}", t.repeat_db);
    }

    #[test]
    fn too_few_or_too_many_takes_fail() {
        let ir = impulse(LEN, AT);
        let one = [TransferTake {
            reference_ir: &ir,
            phone_ir: &ir,
        }];
        assert!(matches!(
            phone_transfer(&one, SAMPLE_RATE, SAMPLE_RATE, None),
            Err(TransferError::TakeCount(1))
        ));
        let nine = vec![
            TransferTake {
                reference_ir: &ir,
                phone_ir: &ir,
            };
            9
        ];
        assert!(matches!(
            phone_transfer(&nine, SAMPLE_RATE, SAMPLE_RATE, None),
            Err(TransferError::TakeCount(9))
        ));
    }

    #[test]
    fn a_silent_recording_fails() {
        let reference = impulse(LEN, AT);
        let silent = vec![0.0_f64; LEN];
        let takes = vec![
            TransferTake {
                reference_ir: &reference,
                phone_ir: &reference,
            },
            TransferTake {
                reference_ir: &reference,
                phone_ir: &silent,
            },
        ];
        assert!(matches!(
            phone_transfer(&takes, SAMPLE_RATE, SAMPLE_RATE, None),
            Err(TransferError::Silent {
                take: 2,
                which: "phone"
            })
        ));
    }

    #[test]
    fn the_file_text_parses_as_a_mic_calibration() {
        let reference = impulse(LEN, AT);
        let phone = fir(&reference, &[1.0, 0.5]);
        let takes = vec![
            TransferTake {
                reference_ir: &reference,
                phone_ir: &phone,
            },
            TransferTake {
                reference_ir: &reference,
                phone_ir: &phone,
            },
        ];
        let t = phone_transfer(&takes, SAMPLE_RATE, SAMPLE_RATE, None).unwrap();
        let text = phone_mic_file_text("Pixel\n8", &t);
        assert!(text.contains("* Phone: Pixel 8"));
        let mic = MicCalibration::parse(&text).expect("file text must parse");
        assert_eq!(mic.points().len(), TRANSFER_POINTS);
        let at_1k = mic.response_db(1_000.0).expect("1 kHz must be covered");
        assert!(at_1k.abs() < 0.05, "at 1 kHz: {at_1k}");
    }
}
