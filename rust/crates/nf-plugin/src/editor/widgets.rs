//! Shared widgets, sliders and glass drawing helpers.
#![allow(clippy::wildcard_imports)]

use super::*;

pub(super) fn draw_switch(ui: &mut egui::Ui, checked: bool, theme: &Theme) -> Response {
    let (rect, response) = ui.allocate_exact_size(Vec2::new(36.0, 20.0), Sense::click());
    response.widget_info(|| {
        egui::WidgetInfo::selected(egui::Role::Switch, true, checked, "Correction")
    });
    let painter = ui.painter();
    let fill = if checked { theme.accent } else { theme.sunken };
    painter.rect_filled(rect, CornerRadius::same(10), fill);
    painter.rect_stroke(
        rect,
        CornerRadius::same(10),
        Stroke::new(
            1.0_f32,
            if checked {
                theme.accent
            } else {
                theme.border_strong
            },
        ),
        StrokeKind::Inside,
    );
    let knob_x = if checked {
        rect.right() - 10.0
    } else {
        rect.left() + 10.0
    };
    painter.circle_filled(
        Pos2::new(knob_x, rect.center().y),
        6.0,
        if checked {
            theme.accent_fg
        } else {
            theme.text_tertiary
        },
    );
    response
}

pub(super) fn latency_label(mode: LatencyMode) -> &'static str {
    match mode {
        LatencyMode::ZeroLatency => "Zero latency",
        LatencyMode::Balanced => "Balanced",
        LatencyMode::LinearPhase => "Linear phase",
    }
}

/// Send `value` to the host if `response` changed it. A whole drag is one
/// gesture, so that the host writes one automation pass and one undo step;
/// typed values and key presses are a gesture each.
pub(super) fn host_edit(
    setter: &ParamSetter,
    param: &FloatParam,
    response: &Response,
    value: f32,
) -> bool {
    let changed = response.changed() && (value - param.value()).abs() > 0.0001;
    let in_drag = response.dragged() || response.drag_stopped();
    if response.drag_started() || (changed && !in_drag) {
        setter.begin_set_parameter(param);
    }
    if changed {
        setter.set_parameter(param, value);
    }
    if response.drag_stopped() || (changed && !in_drag) {
        setter.end_set_parameter(param);
    }
    changed
}

pub(super) const SLIDER_LABEL_WIDTH: f32 = 42.0;
pub(super) const SLIDER_VALUE_WIDTH: f32 = 70.0;

/// Add a slider with a rail radius of its own. egui draws the fill past the
/// handle by the corner radius, so the capsule radius of the other widgets
/// would run it across the panel.
pub(super) fn slider(ui: &mut egui::Ui, slider: egui::Slider<'_>) -> egui::Response {
    ui.scope(|ui| {
        ui.visuals_mut().selection.bg_fill = ui.visuals().hyperlink_color;
        let widgets = &mut ui.visuals_mut().widgets;
        for state in [
            &mut widgets.noninteractive,
            &mut widgets.inactive,
            &mut widgets.hovered,
            &mut widgets.active,
            &mut widgets.open,
        ] {
            state.corner_radius = CornerRadius::same(4);
        }
        ui.add(slider)
    })
    .inner
}

pub(super) fn param_slider(
    ui: &mut egui::Ui,
    setter: &ParamSetter,
    param: &FloatParam,
    label: &str,
    range: std::ops::RangeInclusive<f32>,
    suffix: &str,
) -> bool {
    let mut edited = param.value();
    let mut changed = false;
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 6.0;
        let name = ui
            .allocate_ui_with_layout(
                Vec2::new(SLIDER_LABEL_WIDTH, ui.spacing().interact_size.y),
                Layout::left_to_right(Align::Center),
                |ui| {
                    ui.set_min_width(SLIDER_LABEL_WIDTH);
                    ui.label(RichText::new(label).size(10.0))
                },
            )
            .inner;
        // Leave room for the value, so the row stays inside its column.
        ui.spacing_mut().slider_width =
            (ui.available_width() - SLIDER_VALUE_WIDTH).clamp(40.0, 140.0);
        let rail = slider(
            ui,
            egui::Slider::new(&mut edited, range.clone()).show_value(false),
        )
        .labelled_by(name.id);
        changed |= host_edit(setter, param, &rail, edited);
        let number = ui
            .add(
                egui::DragValue::new(&mut edited)
                    .range(range)
                    .speed(0.1)
                    .fixed_decimals(1)
                    .suffix(suffix),
            )
            .labelled_by(name.id);
        changed |= host_edit(setter, param, &number, edited);
    });
    changed
}

pub(super) fn badge(ui: &mut egui::Ui, theme: &Theme, text: &str) {
    Frame::new()
        .fill(theme.sunken)
        .stroke(Stroke::new(1.0_f32, theme.border))
        .corner_radius(CornerRadius::same(5))
        .inner_margin(Margin::symmetric(7, 3))
        .show(ui, |ui| {
            // A row of its own: in the header row the label would take the
            // full header height.
            ui.horizontal(|ui| {
                ui.label(
                    RichText::new(text)
                        .monospace()
                        .size(8.0)
                        .color(theme.text_secondary),
                );
            });
        });
}

pub(super) fn overline(ui: &mut egui::Ui, text: &str, theme: &Theme) {
    ui.label(
        RichText::new(text)
            .monospace()
            .size(8.0)
            .strong()
            .color(theme.text_tertiary),
    );
}

/// A rounded rectangle filled with a vertical gradient (triangle fan).
pub(super) fn gradient_mesh(rect: Rect, radius: f32, top: Color32, bottom: Color32) -> egui::Mesh {
    if rect.width() <= 0.0 || rect.height() <= 0.0 {
        return egui::Mesh::default();
    }
    let r = radius.clamp(0.0, rect.width().min(rect.height()) / 2.0);
    let mut points = Vec::new();
    egui::epaint::tessellator::path::rounded_rectangle(
        &mut points,
        egui::epaint::RoundedRect::new(rect, egui::epaint::CornerRadiusF32::same(r)),
    );
    let color_at = |y: f32| {
        crate::theme::mix(
            top,
            bottom,
            ((y - rect.top()) / rect.height()).clamp(0.0, 1.0),
        )
    };
    let mut mesh = egui::Mesh::default();
    mesh.colored_vertex(rect.center(), color_at(rect.center().y));
    for point in &points {
        mesh.colored_vertex(*point, color_at(point.y));
    }
    let n = points.len() as u32;
    for i in 0..n {
        mesh.add_triangle(0, 1 + i, 1 + (i + 1) % n);
    }
    mesh
}

/// A soft accent glow around a rounded rect.
pub(super) fn glow_shape(rect: Rect, radius: f32, color: Color32, strength: f32) -> egui::Shape {
    egui::Shape::from(
        egui::epaint::Shadow {
            offset: [0, 0],
            blur: 14,
            spread: 1,
            color: color.gamma_multiply(0.45 * strength),
        }
        .as_shape(rect, CornerRadius::same(radius.clamp(0.0, 255.0) as u8)),
    )
}

/// The glass card look: shadow, gradient fill, rim stroke, top highlight.
pub(super) fn glass_shapes(
    rect: Rect,
    radius: f32,
    top: Color32,
    bottom: Color32,
    theme: &Theme,
    shadow: bool,
) -> Vec<egui::Shape> {
    let cr = CornerRadius::same(radius.clamp(0.0, 255.0) as u8);
    let r = radius.clamp(0.0, rect.width().min(rect.height()) / 2.0);
    let mut shapes = Vec::new();
    if shadow {
        shapes.push(egui::Shape::from(
            egui::epaint::Shadow {
                offset: [0, 6],
                blur: 18,
                spread: 0,
                color: theme.shadow,
            }
            .as_shape(rect, cr),
        ));
    }
    shapes.push(egui::Shape::mesh(gradient_mesh(rect, radius, top, bottom)));
    shapes.push(egui::Shape::rect_stroke(
        rect,
        cr,
        Stroke::new(1.0_f32, theme.border),
        StrokeKind::Inside,
    ));
    if rect.width() > 2.0 * r {
        shapes.push(egui::Shape::line_segment(
            [
                Pos2::new(rect.left() + r, rect.top() + 1.0),
                Pos2::new(rect.right() - r, rect.top() + 1.0),
            ],
            Stroke::new(1.0_f32, theme.highlight),
        ));
    }
    shapes
}

/// A glass panel that paints its background behind the framed contents.
pub(super) fn glass_frame<R>(
    ui: &mut egui::Ui,
    theme: &Theme,
    radius: f32,
    margin: Margin,
    shadow: bool,
    add_contents: impl FnOnce(&mut egui::Ui) -> R,
) -> egui::InnerResponse<R> {
    let background = ui.painter().add(egui::Shape::Noop);
    let inner = Frame::new().inner_margin(margin).show(ui, add_contents);
    ui.painter().set(
        background,
        egui::Shape::Vec(glass_shapes(
            inner.response.rect,
            radius,
            theme.glass_top,
            theme.glass_bottom,
            theme,
            shadow,
        )),
    );
    inner
}

#[cfg(test)]
mod glass_tests {
    use super::*;

    #[test]
    fn gradient_mesh_fills_vertical_gradient() {
        let rect = Rect::from_min_size(Pos2::ZERO, Vec2::new(100.0, 40.0));
        let mesh = gradient_mesh(rect, 10.0, Color32::WHITE, Color32::BLACK);
        assert!(mesh.vertices.len() > 4);
        assert_eq!(mesh.indices.len() % 3, 0);
        let top = mesh
            .vertices
            .iter()
            .min_by(|a, b| a.pos.y.total_cmp(&b.pos.y))
            .expect("top vertex");
        let bottom = mesh
            .vertices
            .iter()
            .max_by(|a, b| a.pos.y.total_cmp(&b.pos.y))
            .expect("bottom vertex");
        assert_eq!(top.color, Color32::WHITE);
        assert_eq!(bottom.color, Color32::BLACK);
    }

    #[test]
    fn gradient_mesh_empty_rect_has_no_vertices() {
        let mesh = gradient_mesh(
            Rect::from_min_size(Pos2::ZERO, Vec2::ZERO),
            10.0,
            Color32::WHITE,
            Color32::BLACK,
        );
        assert!(mesh.vertices.is_empty());
    }

    #[test]
    fn glass_shapes_counts_shadow_and_highlight() {
        let rect = Rect::from_min_size(Pos2::ZERO, Vec2::new(100.0, 40.0));
        let theme = Theme::resolve(Default::default());
        let with_shadow = glass_shapes(
            rect,
            10.0,
            theme.glass_top,
            theme.glass_bottom,
            &theme,
            true,
        );
        assert_eq!(with_shadow.len(), 4);
        let without_shadow = glass_shapes(
            rect,
            10.0,
            theme.glass_top,
            theme.glass_bottom,
            &theme,
            false,
        );
        assert_eq!(without_shadow.len(), 3);
    }
}
