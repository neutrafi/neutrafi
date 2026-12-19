//! Response graph: scale mapping, curve and mesh geometry, and the drawn
//! labels of the whole graph, rendered through a headless egui context.

use super::*;

fn scale(y_max: f32) -> GraphScale {
    GraphScale {
        plot: Rect::from_min_max(Pos2::new(0.0, 0.0), Pos2::new(200.0, 100.0)),
        y_max,
    }
}

fn assert_near(actual: f32, expected: f32) {
    assert!(
        (actual - expected).abs() < 0.01,
        "expected {expected}, got {actual}"
    );
}

fn collect_texts(shape: &egui::Shape, out: &mut Vec<String>) {
    match shape {
        egui::Shape::Text(text) => out.push(text.galley.text().to_owned()),
        egui::Shape::Vec(shapes) => {
            for shape in shapes {
                collect_texts(shape, out);
            }
        }
        _ => {}
    }
}

/// Draw the graph at 760x480 and return every text label it painted.
fn rendered_labels(snapshot: &EditorSnapshot, compact: bool) -> Vec<String> {
    let theme = Theme::resolve(AppearanceSettings::default());
    let ctx = egui::Context::default();
    let input = egui::RawInput {
        screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(760.0, 480.0))),
        ..Default::default()
    };
    let output = ctx.run_ui(input, |ui| {
        egui::CentralPanel::default()
            .frame(egui::Frame::NONE)
            .show(ui, |ui| draw_graph(ui, snapshot, &theme, 240.0, compact));
    });
    let mut labels = Vec::new();
    for clipped in &output.shapes {
        collect_texts(&clipped.shape, &mut labels);
    }
    output.drop_without_applying_deltas();
    labels
}

/// Weight of everything painted on one layer so far: one per primitive, and one
/// per mesh vertex. Read from the graphics layer, so it does not depend on how
/// egui groups shapes when it hands them back.
fn painted_weight(ctx: &egui::Context, layer: egui::LayerId) -> usize {
    ctx.graphics(|layers| {
        layers.get(layer).map_or(0, |list| {
            list.all_entries()
                .map(|clipped| paint_weight(&clipped.shape))
                .sum()
        })
    })
}

fn paint_weight(shape: &egui::Shape) -> usize {
    match shape {
        egui::Shape::Vec(shapes) => shapes.iter().map(paint_weight).sum(),
        egui::Shape::Mesh(mesh) => mesh.vertices.len(),
        _ => 1,
    }
}

/// Weight each painter closure adds, all in one frame, in order.
fn weights_per_paint(paints: &[&dyn Fn(&egui::Painter)]) -> Vec<usize> {
    let ctx = egui::Context::default();
    let input = egui::RawInput {
        screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(200.0, 200.0))),
        ..Default::default()
    };
    let mut weights = Vec::new();
    let output = ctx.run_ui(input, |ui| {
        weights.clear();
        let layer = ui.layer_id();
        for paint in paints {
            let before = painted_weight(ui.ctx(), layer);
            paint(ui.painter());
            weights.push(painted_weight(ui.ctx(), layer) - before);
        }
    });
    output.drop_without_applying_deltas();
    weights
}

fn profile_snapshot() -> EditorSnapshot {
    let frequencies = crate::snapshot::graph_frequencies();
    let mut snapshot = EditorSnapshot::for_sample_rate(48_000);
    snapshot.status.profile_id = Some("studio-room".to_string());
    snapshot.target_label = "Preference".to_string();
    snapshot.correction_db = frequencies.iter().map(|_| -1.5).collect();
    snapshot.target_db = frequencies.iter().map(|_| 2.0).collect();
    snapshot.result_db = frequencies.iter().map(|_| 0.5).collect();
    snapshot.frequencies = frequencies;
    snapshot
}

#[test]
fn db_label_uses_signs_and_a_true_minus() {
    let cases = [
        (18.0, "+18"),
        (6.0, "+6"),
        (-6.0, "\u{2212}6"),
        (-18.0, "\u{2212}18"),
        (0.0, "0"),
        (-0.0, "0"),
    ];
    for (db, expected) in cases {
        assert_eq!(db_label(db), expected, "db {db}");
    }
}

#[test]
fn scale_maps_audio_range_logarithmically_onto_the_plot() {
    let scale = scale(12.0);
    let cases = [
        (20.0, 0.0),
        (200.0, 200.0 / 3.0),
        (2_000.0, 400.0 / 3.0),
        (20_000.0, 200.0),
    ];
    for (frequency, expected_x) in cases {
        assert_near(scale.x(frequency), expected_x);
    }
}

#[test]
fn scale_maps_gain_linearly_and_clamps_past_the_range() {
    let scale = scale(12.0);
    let cases = [
        (0.0, 50.0),
        (12.0, 0.0),
        (-12.0, 100.0),
        (6.0, 25.0),
        (48.0, 0.0),
        (-48.0, 100.0),
    ];
    for (db, expected_y) in cases {
        assert_near(scale.y(db), expected_y);
    }
}

#[test]
fn curve_points_pair_each_value_with_its_frequency() {
    let scale = scale(12.0);
    let points = curve_points(&[20.0, 20_000.0], &[12.0, -12.0], &scale);
    assert_eq!(points.len(), 2);
    assert_near(points[0].x, 0.0);
    assert_near(points[0].y, 0.0);
    assert_near(points[1].x, 200.0);
    assert_near(points[1].y, 100.0);
}

#[test]
fn curve_points_is_empty_when_it_cannot_form_a_line() {
    let scale = scale(12.0);
    let cases: [(&[f32], &[f32]); 4] = [
        (&[20.0, 100.0], &[0.0]),
        (&[20.0], &[0.0]),
        (&[], &[]),
        (&[20.0], &[0.0, 1.0]),
    ];
    for (frequencies, values) in cases {
        assert!(
            curve_points(frequencies, values, &scale).is_empty(),
            "{frequencies:?} / {values:?}"
        );
    }
}

#[test]
fn area_mesh_needs_two_points() {
    let plot = Rect::from_min_max(Pos2::ZERO, Pos2::new(100.0, 100.0));
    let color = Color32::WHITE;
    for points in [vec![], vec![Pos2::new(10.0, 10.0)]] {
        assert!(area_mesh(&points, plot, color, 1.0).is_empty());
    }
}

#[test]
fn area_mesh_fills_from_the_curve_down_to_the_plot_floor() {
    let plot = Rect::from_min_max(Pos2::ZERO, Pos2::new(100.0, 100.0));
    let points = [
        Pos2::new(0.0, 20.0),
        Pos2::new(50.0, 60.0),
        Pos2::new(100.0, 90.0),
    ];
    let mesh = area_mesh(&points, plot, Color32::WHITE, 1.0);

    assert_eq!(mesh.vertices.len(), points.len() * 3);
    assert_eq!(mesh.indices.len(), (points.len() - 1) * 12);
    for (index, point) in points.iter().enumerate() {
        let curve = mesh.vertices[index * 3];
        let floor = mesh.vertices[index * 3 + 2];
        assert_near(curve.pos.x, point.x);
        assert_near(curve.pos.y, point.y);
        assert_near(floor.pos.y, plot.bottom());
        assert_eq!(floor.color, Color32::TRANSPARENT);
        assert!(curve.color.a() > 0, "curve edge is transparent at {index}");
    }
}

#[test]
fn area_mesh_clamps_points_below_the_plot_and_scales_with_glow() {
    let plot = Rect::from_min_max(Pos2::ZERO, Pos2::new(100.0, 100.0));
    let below = [Pos2::new(0.0, 150.0), Pos2::new(100.0, 40.0)];
    let mesh = area_mesh(&below, plot, Color32::WHITE, 1.0);
    for vertex in &mesh.vertices {
        assert!(vertex.pos.y <= plot.bottom() + 0.01, "{:?}", vertex.pos);
    }

    let top = [Pos2::new(0.0, 10.0), Pos2::new(100.0, 10.0)];
    let weak = area_mesh(&top, plot, Color32::WHITE, 0.0).vertices[0]
        .color
        .a();
    let strong = area_mesh(&top, plot, Color32::WHITE, 1.0).vertices[0]
        .color
        .a();
    assert!(weak > 0);
    assert!(strong > weak, "glow {strong} not above floor {weak}");
}

#[test]
fn tolerance_band_pairs_vertices_and_ignores_unmatched_tail() {
    let scale = scale(12.0);
    let color = Color32::WHITE;
    assert!(tolerance_band_mesh(&[20.0], &[0.0], &scale, color).is_empty());
    assert!(tolerance_band_mesh(&[], &[], &scale, color).is_empty());

    let mesh = tolerance_band_mesh(&[20.0, 200.0, 2_000.0], &[0.0, 0.0], &scale, color);
    assert_eq!(mesh.vertices.len(), 4);
    assert_eq!(mesh.indices.len(), 6);
}

#[test]
fn glow_line_needs_two_points_and_adds_glow_then_line() {
    let color = Color32::WHITE;
    let points = vec![Pos2::new(0.0, 0.0), Pos2::new(10.0, 10.0)];
    let weights = weights_per_paint(&[
        &|painter| paint_glow_line(painter, vec![Pos2::ZERO], color, 2.0, 1.0),
        &|painter| paint_glow_line(painter, points.clone(), color, 2.0, 1.0),
    ]);
    assert_eq!(weights, [0, 4], "three glow strokes and the line");
}

#[test]
fn area_paints_one_shape_only_when_it_has_a_mesh() {
    let plot = Rect::from_min_max(Pos2::ZERO, Pos2::new(100.0, 100.0));
    let points = [Pos2::new(0.0, 10.0), Pos2::new(100.0, 20.0)];
    let weights = weights_per_paint(&[
        &|painter| paint_area(painter, &[], plot, Color32::WHITE, 1.0),
        &|painter| paint_area(painter, &points, plot, Color32::WHITE, 1.0),
    ]);
    assert_eq!(weights, [0, 6], "one mesh of six vertices");
}

#[test]
fn tolerance_band_paints_one_shape_only_when_it_has_a_mesh() {
    let scale = scale(12.0);
    let color = Color32::WHITE;
    let snapshot = EditorSnapshot {
        frequencies: vec![20.0, 200.0],
        target_db: vec![0.0, 3.0],
        ..EditorSnapshot::default()
    };
    let empty = EditorSnapshot {
        frequencies: Vec::new(),
        target_db: Vec::new(),
        ..EditorSnapshot::default()
    };
    let weights = weights_per_paint(&[
        &|painter| paint_tolerance_band(painter, &empty, &scale, color),
        &|painter| paint_tolerance_band(painter, &snapshot, &scale, color),
    ]);
    assert_eq!(
        weights,
        [0, 4],
        "empty band adds nothing; one strip of four vertices"
    );
}

#[test]
fn graph_without_a_profile_shows_the_empty_card_and_no_legend() {
    let labels = rendered_labels(&EditorSnapshot::default(), false);
    assert!(labels.iter().any(|label| label == "No profile selected"));
    assert!(labels
        .iter()
        .any(|label| label.starts_with("Choose a desktop profile")));
    assert!(!labels.iter().any(|label| label == "Result"));
    // The grid and axes are drawn even with no curve.
    assert!(labels.iter().any(|label| label == "\u{2212}18"));
    assert!(labels.iter().any(|label| label == "20k"));
}

#[test]
fn graph_with_a_profile_draws_legend_and_target_label() {
    let labels = rendered_labels(&profile_snapshot(), false);
    for expected in [
        "Result",
        "Target",
        "Correction",
        "Preference \u{00B7} correction + target",
    ] {
        assert!(labels.iter().any(|label| label == expected), "{expected}");
    }
    assert!(!labels.iter().any(|label| label == "No profile selected"));
}

#[test]
fn compact_graph_uses_fewer_frequency_labels() {
    let full = rendered_labels(&profile_snapshot(), false);
    let compact = rendered_labels(&profile_snapshot(), true);
    assert!(full.iter().any(|label| label == "50"));
    assert!(!compact.iter().any(|label| label == "50"));
    for shared in ["20", "100", "1k", "10k", "20k"] {
        assert!(compact.iter().any(|label| label == shared), "{shared}");
    }
}
