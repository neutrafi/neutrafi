//! Response graph drawing.
#![allow(clippy::wildcard_imports)]

use super::*;

/// Fixed ±18 dB range of the response graph (27-glass-directions drawChart).
pub(super) const GRAPH_DB: f32 = 18.0;

pub(super) fn draw_graph(
    ui: &mut egui::Ui,
    snapshot: &EditorSnapshot,
    theme: &Theme,
    height: f32,
    compact: bool,
) {
    let width = ui.available_width();
    let (rect, _) = ui.allocate_exact_size(Vec2::new(width, height), Sense::hover());
    let card_radius = 18.0;
    ui.painter().extend(glass_shapes(
        rect,
        card_radius,
        theme.glass_top,
        theme.glass_bottom,
        theme,
        true,
    ));
    let painter = ui.painter_at(rect);

    let left = if compact { 32.0 } else { 40.0 };
    let plot = Rect::from_min_max(
        Pos2::new(
            rect.left() + left,
            rect.top() + if compact { 24.0 } else { 28.0 },
        ),
        Pos2::new(rect.right() - 16.0, rect.bottom() - 20.0),
    );

    let scale = GraphScale {
        plot,
        y_max: GRAPH_DB,
    };
    let x_for = |frequency: f32| scale.x(frequency);
    let y_for = |db: f32| scale.y(db);
    let label_font = FontId::new(8.5, FontFamily::Proportional);

    // Grid: ±18 dB in 6 dB steps with true-minus labels, decade lines only.
    for db in [18.0_f32, 12.0, 6.0, 0.0, -6.0, -12.0, -18.0] {
        let y = y_for(db);
        painter.line_segment(
            [Pos2::new(plot.left(), y), Pos2::new(plot.right(), y)],
            Stroke::new(
                1.0_f32,
                if db == 0.0 {
                    theme.axis_line
                } else {
                    theme.grid_minor
                },
            ),
        );
        painter.text(
            Pos2::new(plot.left() - 8.0, y),
            Align2::RIGHT_CENTER,
            db_label(db),
            label_font.clone(),
            theme.axis_label,
        );
    }
    for frequency in [100.0_f32, 1_000.0, 10_000.0] {
        let x = x_for(frequency);
        painter.line_segment(
            [Pos2::new(x, plot.top()), Pos2::new(x, plot.bottom())],
            Stroke::new(1.0_f32, theme.grid_minor),
        );
    }
    let frequency_labels: &[(f32, &str)] = if compact {
        &[
            (20.0, "20"),
            (100.0, "100"),
            (1_000.0, "1k"),
            (10_000.0, "10k"),
            (20_000.0, "20k"),
        ]
    } else {
        &[
            (20.0, "20"),
            (50.0, "50"),
            (100.0, "100"),
            (200.0, "200"),
            (500.0, "500"),
            (1_000.0, "1k"),
            (2_000.0, "2k"),
            (5_000.0, "5k"),
            (10_000.0, "10k"),
            (20_000.0, "20k"),
        ]
    };
    for &(frequency, label) in frequency_labels {
        let align = if frequency <= 20.0 {
            Align2::LEFT_TOP
        } else if frequency >= 20_000.0 {
            Align2::RIGHT_TOP
        } else {
            Align2::CENTER_TOP
        };
        painter.text(
            Pos2::new(x_for(frequency), plot.bottom() + 5.0),
            align,
            label,
            label_font.clone(),
            theme.axis_label,
        );
    }

    if !snapshot.has_curve_data() && snapshot.result_db.iter().all(|value| *value == 0.0) {
        let card = Rect::from_center_size(
            plot.center(),
            Vec2::new((plot.width() - 40.0).min(380.0), 76.0),
        );
        painter.extend(glass_shapes(
            card,
            16.0,
            theme.overlay,
            theme.overlay,
            theme,
            true,
        ));
        painter.text(
            Pos2::new(card.left() + 16.0, card.top() + 16.0),
            Align2::LEFT_TOP,
            "No profile selected",
            FontId::new(12.5, FontFamily::Proportional),
            theme.text,
        );
        painter.text(
            Pos2::new(card.left() + 16.0, card.top() + 38.0),
            Align2::LEFT_TOP,
            "Choose a desktop profile above, or keep the stored correction.",
            FontId::new(9.5, FontFamily::Proportional),
            theme.text_secondary,
        );
        return;
    }

    // Target tolerance band: exactly one ±2.4 dB envelope around the target
    // curve. It is drawn as a triangle strip rather than a convex polygon,
    // because the envelope is not convex and `convex_polygon` would fill the
    // area between distant lobes and obscure other shaded regions.
    if snapshot.target_db.iter().any(|value| value.abs() > 0.01) {
        paint_tolerance_band(&painter, snapshot, &scale, theme.series_band);
    }

    let result = curve_points(&snapshot.frequencies, &snapshot.result_db, &scale);
    paint_area(&painter, &result, plot, theme.series_result, theme.glow);
    let correction = curve_points(&snapshot.frequencies, &snapshot.correction_db, &scale);
    if correction.len() > 1 {
        painter.add(egui::Shape::line(
            correction,
            Stroke::new(1.2_f32, theme.series_correction),
        ));
    }
    let target = curve_points(&snapshot.frequencies, &snapshot.target_db, &scale);
    if target.len() > 1 {
        painter.add(egui::Shape::dashed_line(
            &target,
            Stroke::new(1.5_f32, theme.series_target),
            6.0,
            5.0,
        ));
    }
    paint_glow_line(&painter, result, theme.series_result, 2.5, theme.glow);

    // Legend and target label.
    let legend_y = rect.top() + if compact { 12.0 } else { 14.0 };
    let mut legend_x = plot.left();
    let legend_font = FontId::new(9.0, FontFamily::Proportional);
    for (label, color, style) in [
        ("Result", theme.series_result, 0),
        ("Target", theme.series_target, 1),
        ("Correction", theme.series_correction, 2),
    ] {
        let start = Pos2::new(legend_x, legend_y);
        let end = Pos2::new(legend_x + 16.0, legend_y);
        match style {
            0 => paint_glow_line(&painter, vec![start, end], color, 2.5, theme.glow),
            1 => {
                painter.add(egui::Shape::dashed_line(
                    &[start, end],
                    Stroke::new(1.5_f32, color),
                    4.0,
                    3.0,
                ));
            }
            _ => {
                painter.line_segment([start, end], Stroke::new(1.2_f32, color));
            }
        }
        let galley =
            painter.layout_no_wrap(label.to_string(), legend_font.clone(), theme.text_secondary);
        let label_width = galley.size().x;
        painter.galley(
            Pos2::new(legend_x + 21.0, legend_y - galley.size().y / 2.0),
            galley,
            theme.text_secondary,
        );
        legend_x += 21.0 + label_width + 14.0;
    }
    painter.text(
        Pos2::new(rect.right() - 16.0, legend_y),
        Align2::RIGHT_CENTER,
        format!("{} · correction + target", snapshot.target_label),
        FontId::new(8.5, FontFamily::Proportional),
        theme.text_tertiary,
    );
}

/// Axis label with a true minus sign (U+2212), never a hyphen.
pub(super) fn db_label(db: f32) -> String {
    if db > 0.0 {
        format!("+{db:.0}")
    } else if db < 0.0 {
        format!("\u{2212}{:.0}", -db)
    } else {
        "0".to_string()
    }
}

pub(super) struct GraphScale {
    pub(super) plot: Rect,
    pub(super) y_max: f32,
}

impl GraphScale {
    pub(super) fn x(&self, frequency: f32) -> f32 {
        let log_min = 20.0_f32.log10();
        let log_max = 20_000.0_f32.log10();
        self.plot.left() + (frequency.log10() - log_min) / (log_max - log_min) * self.plot.width()
    }

    pub(super) fn y(&self, db: f32) -> f32 {
        self.plot.center().y - (db / self.y_max).clamp(-1.0, 1.0) * self.plot.height() / 2.0
    }
}

pub(super) fn curve_points(frequencies: &[f32], values: &[f32], scale: &GraphScale) -> Vec<Pos2> {
    if values.len() < 2 || frequencies.len() < values.len() {
        return Vec::new();
    }
    values
        .iter()
        .zip(frequencies)
        .map(|(value, frequency)| Pos2::new(scale.x(*frequency), scale.y(*value)))
        .collect()
}

/// A line with a glow: wide low-alpha strokes under the line itself, since
/// egui has no blur.
pub(super) fn paint_glow_line(
    painter: &egui::Painter,
    points: Vec<Pos2>,
    color: Color32,
    width: f32,
    glow: f32,
) {
    if points.len() < 2 {
        return;
    }
    for (extra, alpha) in [(10.0, 0.06), (6.0, 0.1), (3.0, 0.18)] {
        painter.add(egui::Shape::line(
            points.clone(),
            Stroke::new(width + extra, color.gamma_multiply(alpha * glow)),
        ));
    }
    painter.add(egui::Shape::line(points, Stroke::new(width, color)));
}

/// Accent light under the result curve, fading toward the plot floor. One
/// gradient for the whole area, measured from the curve's peak, with a fast
/// falloff so it reads as light rather than a slab (the desktop
/// `ResponseCurve`).
pub(super) fn area_mesh(points: &[Pos2], plot: Rect, color: Color32, glow: f32) -> egui::Mesh {
    let mut mesh = egui::Mesh::default();
    if points.len() < 2 {
        return mesh;
    }
    let top = points
        .iter()
        .map(|point| point.y)
        .fold(f32::INFINITY, f32::min);
    let span = (plot.bottom() - top).max(1.0);
    let knee = top + 0.45 * span;
    let strength = glow.max(0.65);
    let alpha_at = |y: f32| {
        let t = ((y - top) / span).clamp(0.0, 1.0);
        let alpha = if t < 0.45 {
            0.28 + (0.08 - 0.28) * t / 0.45
        } else {
            0.08 * (1.0 - (t - 0.45) / 0.55)
        };
        color.gamma_multiply(alpha * strength)
    };
    for point in points {
        let y = point.y.min(plot.bottom());
        let mid = knee.max(y);
        mesh.colored_vertex(Pos2::new(point.x, y), alpha_at(y));
        mesh.colored_vertex(Pos2::new(point.x, mid), alpha_at(mid));
        mesh.colored_vertex(Pos2::new(point.x, plot.bottom()), Color32::TRANSPARENT);
    }
    for index in 0..points.len() as u32 - 1 {
        let column = index * 3;
        let next = column + 3;
        mesh.add_triangle(column, column + 1, next);
        mesh.add_triangle(column + 1, next + 1, next);
        mesh.add_triangle(column + 1, column + 2, next + 1);
        mesh.add_triangle(column + 2, next + 2, next + 1);
    }
    mesh
}

pub(super) fn paint_area(
    painter: &egui::Painter,
    points: &[Pos2],
    plot: Rect,
    color: Color32,
    glow: f32,
) {
    let mesh = area_mesh(points, plot, color, glow);
    if !mesh.is_empty() {
        painter.add(egui::Shape::mesh(mesh));
    }
}

/// Half-height of the target tolerance band in dB.
pub(super) const TARGET_BAND_DB: f32 = 2.4;

/// Build the band as a triangle strip so the fill follows the target curve.
/// A convex polygon would bridge between lobes and produce a region much wider
/// than ±2.4 dB.
pub(super) fn tolerance_band_mesh(
    frequencies: &[f32],
    target_db: &[f32],
    scale: &GraphScale,
    color: Color32,
) -> egui::Mesh {
    let mut mesh = egui::Mesh::default();
    let count = frequencies.len().min(target_db.len());
    if count < 2 {
        return mesh;
    }
    for index in 0..count {
        let x = scale.x(frequencies[index]);
        let value = target_db[index];
        mesh.colored_vertex(Pos2::new(x, scale.y(value + TARGET_BAND_DB)), color);
        mesh.colored_vertex(Pos2::new(x, scale.y(value - TARGET_BAND_DB)), color);
    }
    for index in 0..count - 1 {
        let base = (index * 2) as u32;
        mesh.add_triangle(base, base + 1, base + 2);
        mesh.add_triangle(base + 1, base + 3, base + 2);
    }
    mesh
}

pub(super) fn paint_tolerance_band(
    painter: &egui::Painter,
    snapshot: &EditorSnapshot,
    scale: &GraphScale,
    color: Color32,
) {
    let mesh = tolerance_band_mesh(&snapshot.frequencies, &snapshot.target_db, scale, color);
    if !mesh.is_empty() {
        painter.add(egui::Shape::mesh(mesh));
    }
}
