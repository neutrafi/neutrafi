use super::{
    interpolate_points, parse_finite, parse_preamp, push_point, push_point_allow_raw, split_fields,
    strip_comment, validate_point_count, validate_points, validate_preamp, ImportError,
};
use nf_profile::{
    HeadphoneCorrection, HeadphoneCorrectionKind, ResponsePoint, MIN_HEADPHONE_CORRECTION_GAIN_DB,
};

/// Most boost a correction made from a measurement asks for. Headphones fall
/// away steeply at both ends, and boosting all of that back only distorts.
const MAX_MEASURED_BOOST_DB: f64 = 6.0;

pub(crate) fn parse_graphic(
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

pub(crate) fn parse_response_table(
    text: &str,
    model_name: &str,
    source: &str,
    sha256: &str,
) -> Result<HeadphoneCorrection, ImportError> {
    let Table { points, lines, .. } = read_table(text)?;
    validate_points(&points, &lines)?;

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

/// A two-column table, before the correction caps are applied.
pub(crate) struct Table {
    /// The gains to play. For a `raw` table, the correction made from it.
    pub(crate) points: Vec<ResponsePoint>,
    pub(crate) lines: Vec<usize>,
    /// The file was a `raw` table: the measured response of a headphone.
    pub(crate) measured: bool,
}

pub(crate) fn read_table(text: &str) -> Result<Table, ImportError> {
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
            // A header names its columns. A number we cannot read is not one.
            let named = line.starts_with(|c: char| c.is_alphabetic() || c == '"' || c == '\'');
            if named && !saw_header && !saw_data {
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
        let frequency = parse_finite(&fields[0], line_number, "frequency")?;
        let gain = parse_finite(&fields[1], line_number, "gain")?;
        // A raw value is an absolute level. The caps are for the gains.
        push_point_allow_raw(&mut points, &mut point_lines, line_number, frequency, gain)?;
    }

    if !saw_data {
        return Err(ImportError::Message(
            "response table contains no data rows".to_string(),
        ));
    }
    if raw_mode {
        correct_measurement(&mut points)?;
        validate_points(&points, &point_lines)?;
    }
    Ok(Table {
        points,
        lines: point_lines,
        measured: raw_mode,
    })
}

/// Turn the measured response of a headphone into its correction: the
/// difference to [`nf_target::headphone_reference_db`], 0 dB at 1 kHz.
fn correct_measurement(points: &mut [ResponsePoint]) -> Result<(), ImportError> {
    validate_point_count(points)?;
    let frequencies: Vec<f64> = points.iter().map(|point| f64::from(point.hz)).collect();
    let excess: Vec<f64> = points
        .iter()
        .map(|point| f64::from(point.db) - nf_target::headphone_reference_db(point.hz.into()))
        .collect();
    // Half an octave: ten bands play this, and a narrow notch at the centre of
    // one must not boost all of it.
    let excess = nf_room::fractional_octave_smoothing(&frequencies, &excess, 2.0)
        .map_err(|error| ImportError::Message(error.to_string()))?;
    for (point, excess) in points.iter_mut().zip(excess) {
        point.db = excess as f32;
    }
    let level = interpolate_points(points, 1_000.0)
        .ok_or_else(|| ImportError::line(1, "a raw response must cover 1 kHz"))?;
    for point in points {
        let gain = level - f64::from(point.db);
        point.db = gain.clamp(
            f64::from(MIN_HEADPHONE_CORRECTION_GAIN_DB),
            MAX_MEASURED_BOOST_DB,
        ) as f32;
    }
    Ok(())
}
