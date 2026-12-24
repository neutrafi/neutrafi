use super::{
    interpolate_points, parse_finite, parse_preamp, push_point, push_point_allow_raw, split_fields,
    strip_comment, validate_points, validate_preamp, ImportError,
};
use nf_profile::{HeadphoneCorrection, HeadphoneCorrectionKind, ResponsePoint};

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
    let (points, point_lines) = table_points(text)?;
    validate_points(&points, &point_lines)?;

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

/// The rows of a two-column table (a `raw` table normalised to 0 dB at 1 kHz)
/// and their line numbers, before the correction caps are applied.
pub(crate) fn table_points(text: &str) -> Result<(Vec<ResponsePoint>, Vec<usize>), ImportError> {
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
        // In raw mode the value is an absolute level; cap-check after
        // normalising to 0 dB at 1 kHz.
        push_point_allow_raw(&mut points, &mut point_lines, line_number, frequency, gain)?;
    }

    if !saw_data {
        return Err(ImportError::Message(
            "response table contains no data rows".to_string(),
        ));
    }
    if raw_mode {
        let reference = interpolate_points(&points, 1_000.0).ok_or_else(|| {
            ImportError::line(1, "raw response must cover 1 kHz to be normalised")
        })?;
        for point in &mut points {
            point.db -= reference as f32;
        }
    }
    Ok((points, point_lines))
}
