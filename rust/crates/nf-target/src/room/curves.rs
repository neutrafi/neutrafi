use super::{
    FineTune, QaWindow, RoomAddon, RoomTargetPreset, ADAPTIVE_SLOPE_RANGE, DEFAULT_ADAPTIVE_SLOPE,
};

pub(crate) fn log2(x: f64) -> f64 {
    x.log2()
}

/// Low shelf: `gain / (1 + (f / corner)^order)`.
pub(crate) fn low(f: f64, corner: f64, gain: f64, order: f64) -> f64 {
    gain / (1.0 + (f / corner).powf(order))
}

/// High shelf: `gain / (1 + (corner / f)^order)`.
fn high(f: f64, corner: f64, gain: f64, order: f64) -> f64 {
    gain / (1.0 + (corner / f).powf(order))
}

/// Gaussian bell on a log2 axis; `width_oct` is the full width at half maximum.
fn bell(f: f64, centre: f64, gain: f64, width_oct: f64) -> f64 {
    let sigma = width_oct / 2.355;
    gain * (-0.5 * (log2(f / centre) / sigma).powi(2)).exp()
}

/// Constant slope in dB/oct about 1 kHz, held level outside `from..=to`.
pub(crate) fn tilt(f: f64, slope: f64, from: f64, to: f64) -> f64 {
    slope * log2(f.clamp(from, to) / 1_000.0)
}

fn preset_raw_db(preset: RoomTargetPreset, adaptive_slope: f64, f: f64) -> f64 {
    match preset {
        RoomTargetPreset::LivingRoomWarm => low(f, 150.0, 6.6, 4.0) + high(f, 1_800.0, -2.4, 4.0),
        RoomTargetPreset::NaturalSlope => tilt(f, -1.0, 20.0, 20_000.0),
        RoomTargetPreset::RoomAdaptive => tilt(f, adaptive_slope, 20.0, 20_000.0),
        RoomTargetPreset::ClassicHifi => tilt(f, -0.86, 160.0, 20_000.0),
        RoomTargetPreset::StudioFlat => 0.0,
        RoomTargetPreset::StudioReference => {
            let slope = if f <= 1_600.0 {
                0.0
            } else if f <= 10_000.0 {
                -1.5 * log2(f / 1_600.0)
            } else {
                -1.5 * log2(10_000.0 / 1_600.0) - 3.0 * log2(f / 10_000.0)
            };
            low(f, 160.0, 1.0, 4.0) + slope
        }
        RoomTargetPreset::CinemaLarge => {
            if f <= 2_000.0 {
                0.0
            } else {
                -3.0 * log2(f / 2_000.0)
            }
        }
        RoomTargetPreset::CinemaSmall => {
            if f <= 2_000.0 {
                0.0
            } else {
                -1.5 * log2(f / 2_000.0)
            }
        }
        RoomTargetPreset::MovieImpact => low(f, 120.0, 5.5, 4.0) + high(f, 4_000.0, -2.5, 4.0),
        RoomTargetPreset::Relaxed => {
            low(f, 150.0, 2.0, 4.0) + high(f, 3_500.0, -3.0, 3.0) + bell(f, 4_500.0, -1.0, 1.0)
        }
        RoomTargetPreset::TightBass => {
            let bass = if f < 35.0 {
                2.0 - 3.0 * log2(35.0 / f)
            } else if f <= 80.0 {
                2.0
            } else if f <= 250.0 {
                2.0 * (1.0 - log2(f / 80.0) / log2(250.0 / 80.0))
            } else {
                0.0
            };
            let treble = if f > 1_500.0 {
                -5.0 * log2(f / 1_500.0) / log2(20_000.0 / 1_500.0)
            } else {
                0.0
            };
            bass + treble
        }
    }
}

fn addon_raw_db(addon: RoomAddon, f: f64) -> f64 {
    match addon {
        RoomAddon::Night => low(f, 150.0, 5.0, 2.0) + high(f, 8_000.0, 1.5, 2.0),
        RoomAddon::Dialogue => bell(f, 300.0, -1.5, 1.6) + bell(f, 2_500.0, 2.5, 1.4),
    }
}

/// Card response in dB at `frequency_hz`, normalised to 0 dB at 1 kHz.
/// `adaptive_slope` is used only by [`RoomTargetPreset::RoomAdaptive`].
/// Returns 0 for a non-finite or non-positive frequency.
pub fn preset_db(preset: RoomTargetPreset, adaptive_slope: f64, frequency_hz: f64) -> f64 {
    if !frequency_hz.is_finite() || frequency_hz <= 0.0 {
        return 0.0;
    }
    preset_raw_db(preset, adaptive_slope, frequency_hz)
        - preset_raw_db(preset, adaptive_slope, 1_000.0)
}

/// Add-on response at full strength, normalised to 0 dB at 1 kHz.
/// Returns 0 for a non-finite or non-positive frequency.
pub fn addon_db(addon: RoomAddon, frequency_hz: f64) -> f64 {
    if !frequency_hz.is_finite() || frequency_hz <= 0.0 {
        return 0.0;
    }
    addon_raw_db(addon, frequency_hz) - addon_raw_db(addon, 1_000.0)
}

/// Fine-tune response: a 2nd-order low shelf at 105 Hz for bass, and a tilt
/// above 1 kHz reaching `treble_db` at 20 kHz (held level above 20 kHz).
/// 0 dB at 1 kHz. Returns 0 for a non-finite or non-positive frequency.
pub fn fine_tune_db(fine_tune: FineTune, frequency_hz: f64) -> f64 {
    if !frequency_hz.is_finite() || frequency_hz <= 0.0 {
        return 0.0;
    }
    let bass = low(frequency_hz, 105.0, fine_tune.bass_db, 2.0)
        - low(1_000.0, 105.0, fine_tune.bass_db, 2.0);
    let treble = if frequency_hz > 1_000.0 {
        fine_tune.treble_db * log2(frequency_hz.min(20_000.0) / 1_000.0) / log2(20.0)
    } else {
        0.0
    };
    bass + treble
}

/// Lower and upper bound of a QA window in dB, or `None` outside 50 Hz–16 kHz.
pub fn qa_window_db(window: QaWindow, frequency_hz: f64) -> Option<(f64, f64)> {
    if !frequency_hz.is_finite() || !(50.0..=16_000.0).contains(&frequency_hz) {
        return None;
    }
    let f = frequency_hz;
    let lower = match window {
        QaWindow::ItuBs1116 => {
            if f < 250.0 {
                -3.0 - 2.0 * log2(250.0 / f)
            } else if f <= 2_000.0 {
                -3.0
            } else {
                -3.0 - 1.5 * log2(f / 2_000.0)
            }
        }
        QaWindow::EbuTech3276 => {
            if f <= 2_000.0 {
                -3.0
            } else {
                -3.0 - log2(f / 2_000.0)
            }
        }
    };
    Some((lower, 3.0))
}

/// Least-squares slope of measured dB against log2(frequency) over
/// 500 Hz–8 kHz, clamped to [`ADAPTIVE_SLOPE_RANGE`]. Returns
/// [`DEFAULT_ADAPTIVE_SLOPE`] when fewer than 3 finite points fall in the band.
pub fn fit_adaptive_slope(points: &[(f64, f64)]) -> f64 {
    let mut xs: Vec<f64> = Vec::new();
    let mut ys: Vec<f64> = Vec::new();
    for &(hz, db) in points {
        if hz.is_finite() && db.is_finite() && (500.0..=8_000.0).contains(&hz) {
            xs.push(log2(hz));
            ys.push(db);
        }
    }
    if xs.len() < 3 {
        return DEFAULT_ADAPTIVE_SLOPE;
    }
    let n = xs.len() as f64;
    let mean_x = xs.iter().sum::<f64>() / n;
    let mean_y = ys.iter().sum::<f64>() / n;
    let mut sxx = 0.0;
    let mut sxy = 0.0;
    for i in 0..xs.len() {
        let dx = xs[i] - mean_x;
        sxx += dx * dx;
        sxy += dx * (ys[i] - mean_y);
    }
    if sxx == 0.0 {
        return DEFAULT_ADAPTIVE_SLOPE;
    }
    (sxy / sxx).clamp(ADAPTIVE_SLOPE_RANGE.0, ADAPTIVE_SLOPE_RANGE.1)
}
