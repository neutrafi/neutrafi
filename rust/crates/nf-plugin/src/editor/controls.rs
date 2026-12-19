//! Target, monitor and output control columns and the meter.
#![allow(clippy::wildcard_imports)]

use super::*;

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct ControlColumns {
    pub(super) target: f32,
    pub(super) monitor: f32,
    pub(super) output: f32,
    pub(super) gap: f32,
}

/// Three responsive columns across the full panel width:
/// Target | Monitor + Latency | Output trim + Headroom + Clip.
pub(super) fn control_columns(available: f32, compact: bool) -> ControlColumns {
    let gap = if compact { 10.0 } else { 14.0 };
    let output = (available * 0.27).clamp(150.0, 190.0);
    let flexible = (available - gap * 2.0 - output).max(240.0);
    let target = flexible * 0.54;
    ControlColumns {
        target,
        monitor: flexible - target,
        output,
        gap,
    }
}

pub(super) fn draw_controls(
    ui: &mut egui::Ui,
    state: &mut EditorState,
    setter: &ParamSetter,
    snapshot: &EditorSnapshot,
    theme: &Theme,
    compact: bool,
) -> f32 {
    Frame::new()
        .fill(theme.raised)
        .stroke(Stroke::new(1.0_f32, theme.border))
        .corner_radius(CornerRadius::same(10))
        .inner_margin(Margin::symmetric(12, 8))
        .show(ui, |ui| {
            let available = ui.available_width();
            // A plain Frame shrinks to its content. Ask for the full slot width
            // so the three columns use the whole editor instead of leaving an
            // empty block on the right.
            ui.set_min_width(available);
            let columns = control_columns(available, compact);
            let mut changed = false;
            ui.horizontal_top(|ui| {
                ui.spacing_mut().item_spacing.x = 0.0;
                let height = 0.0;
                ui.allocate_ui_with_layout(
                    Vec2::new(columns.target, height),
                    Layout::top_down(Align::Min),
                    |ui| {
                        ui.set_width(columns.target);
                        ui.spacing_mut().item_spacing.x = 6.0;
                        changed |= draw_target_column(ui, state, setter, theme);
                        #[cfg(test)]
                        check_column_bounds(ui, columns.target);
                    },
                );
                ui.add_space(columns.gap);
                ui.allocate_ui_with_layout(
                    Vec2::new(columns.monitor, height),
                    Layout::top_down(Align::Min),
                    |ui| {
                        ui.set_width(columns.monitor);
                        ui.spacing_mut().item_spacing.x = 6.0;
                        draw_monitor_column(ui, state, setter, theme);
                        #[cfg(test)]
                        check_column_bounds(ui, columns.monitor);
                    },
                );
                ui.add_space(columns.gap);
                ui.allocate_ui_with_layout(
                    Vec2::new(columns.output, height),
                    Layout::top_down(Align::Min),
                    |ui| {
                        ui.set_width(columns.output);
                        ui.spacing_mut().item_spacing.x = 6.0;
                        draw_output_column(ui, state, setter, snapshot, theme, compact);
                        #[cfg(test)]
                        check_column_bounds(ui, columns.output);
                    },
                );
            });
            if changed {
                state.reload_worker();
            }
        })
        .response
        .rect
        .height()
}

#[cfg(test)]
pub(super) fn check_column_bounds(ui: &egui::Ui, width: f32) {
    if !ui.ctx().data(|data| {
        data.get_temp::<bool>(egui::Id::unique("check-control-bounds"))
            .unwrap_or(false)
    }) || !ui.is_enabled()
    {
        return;
    }
    let controls = ui.min_rect();
    let column = Rect::from_min_size(
        ui.max_rect().min,
        Vec2::new(width, ui.ctx().viewport_rect().height()),
    );
    let window = ui.ctx().viewport_rect();
    assert!(
        controls.left() >= column.left() - 0.1 && controls.right() <= column.right() + 0.1,
        "controls {controls:?} exceed column {column:?}"
    );
    assert!(
        window.contains_rect(controls),
        "controls {controls:?} exceed window {window:?}"
    );
}

/// Sync the visible target picker with the host parameter. Host automation
/// writes the parameter while the editor is open, so the picker cannot keep
/// its own copy forever.
pub(super) fn sync_target_mode(state: &mut EditorState) {
    let current = state.params.target_mode.value();
    if current != state.target_mode_ui {
        state.target_mode_ui = current;
    }
}

pub(super) fn draw_target_column(
    ui: &mut egui::Ui,
    state: &mut EditorState,
    setter: &ParamSetter,
    theme: &Theme,
) -> bool {
    sync_target_mode(state);
    let mut changed = false;
    let current_mode = state.target_mode_ui;

    ui.horizontal(|ui| {
        overline(ui, "TARGET", theme);
        ui.add_space(4.0);
        let mut selected = current_mode;
        egui::ComboBox::from_id_salt("nf-target-picker")
            .width((ui.available_width() - 46.0).clamp(84.0, 132.0))
            .selected_text(RichText::new(selected.label()).size(10.0))
            .show_ui(ui, |ui| {
                for mode in [
                    TargetMode::Profile,
                    TargetMode::Preference,
                    TargetMode::Flat,
                    TargetMode::Custom,
                ] {
                    if ui
                        .selectable_label(selected == mode, mode.label())
                        .clicked()
                    {
                        selected = mode;
                    }
                }
            });
        if selected != current_mode {
            state.target_mode_ui = selected;
            setter.begin_set_parameter(&state.params.target_mode);
            setter.set_parameter(&state.params.target_mode, selected);
            setter.end_set_parameter(&state.params.target_mode);
            changed = true;
        }
    });

    if current_mode.uses_bass_tilt() {
        changed |= param_slider(
            ui,
            setter,
            &state.params.target_bass_db,
            "Bass",
            -6.0..=12.0,
            " dB",
        );
        changed |= param_slider(
            ui,
            setter,
            &state.params.target_tilt_db,
            "Tilt",
            -12.0..=6.0,
            " dB",
        );
    }
    if current_mode.uses_treble() {
        changed |= param_slider(
            ui,
            setter,
            &state.params.target_treble_db,
            "Treble",
            -6.0..=6.0,
            " dB",
        );
    }
    if current_mode == TargetMode::Profile {
        ui.label(
            RichText::new(
                "Using the target stored in the desktop profile. Choose Preference, Flat or Custom to override it.",
            )
            .size(10.5)
            .color(theme.text_tertiary),
        );
    }
    changed
}

pub(super) fn draw_monitor_column(
    ui: &mut egui::Ui,
    state: &mut EditorState,
    setter: &ParamSetter,
    theme: &Theme,
) {
    overline(ui, "MONITOR", theme);
    param_slider(
        ui,
        setter,
        &state.params.dry_wet,
        "Strength",
        0.0..=100.0,
        " %",
    );
    ui.add_space(3.0);
    overline(ui, "LATENCY", theme);
    ui.horizontal(|ui| {
        let mut mode = state.params.latency_mode.value();
        egui::ComboBox::from_id_salt("nf-latency-picker")
            .width((ui.available_width() - 6.0).clamp(96.0, 150.0))
            .selected_text(RichText::new(latency_label(mode)).size(10.0))
            .show_ui(ui, |ui| {
                for candidate in [
                    LatencyMode::ZeroLatency,
                    LatencyMode::Balanced,
                    LatencyMode::LinearPhase,
                ] {
                    if candidate.is_implemented() {
                        if ui
                            .selectable_label(mode == candidate, latency_label(candidate))
                            .clicked()
                        {
                            mode = candidate;
                        }
                    } else {
                        ui.add_enabled(
                            false,
                            egui::Button::new(format!(
                                "{} · Not available yet",
                                latency_label(candidate)
                            )),
                        );
                    }
                }
            });
        if mode != state.params.latency_mode.value() {
            setter.begin_set_parameter(&state.params.latency_mode);
            setter.set_parameter(&state.params.latency_mode, mode);
            setter.end_set_parameter(&state.params.latency_mode);
        }
    });
    let mode = state.params.latency_mode.value();
    if !mode.is_implemented() {
        ui.label(
            RichText::new("Not available yet. Zero latency is used.")
                .size(10.5)
                .color(theme.warning),
        );
    }
}

pub(super) fn draw_output_column(
    ui: &mut egui::Ui,
    state: &mut EditorState,
    setter: &ParamSetter,
    snapshot: &EditorSnapshot,
    theme: &Theme,
    compact: bool,
) {
    overline(ui, "OUTPUT TRIM", theme);
    ui.horizontal(|ui| {
        output_knob(ui, state, setter, theme, compact);
        ui.vertical(|ui| {
            let mut trim = state.params.output_trim_db.value();
            if ui
                .add(
                    egui::DragValue::new(&mut trim)
                        .range(-24.0..=12.0)
                        .speed(0.1)
                        .fixed_decimals(1)
                        .suffix(" dB"),
                )
                .changed()
            {
                setter.begin_set_parameter(&state.params.output_trim_db);
                setter.set_parameter(&state.params.output_trim_db, trim);
                setter.end_set_parameter(&state.params.output_trim_db);
            }
            draw_meter(ui, state, theme, if compact { 18.0 } else { 22.0 });
        });
    });

    ui.add_space(3.0);
    ui.horizontal(|ui| {
        overline(ui, "HEADROOM", theme);
    });
    ui.horizontal(|ui| {
        let mut preamp = state.params.preamp_db.value();
        if ui
            .add(
                egui::DragValue::new(&mut preamp)
                    .range(-24.0..=12.0)
                    .speed(0.1)
                    .fixed_decimals(1)
                    .suffix(" dB"),
            )
            .changed()
        {
            setter.begin_set_parameter(&state.params.preamp_db);
            setter.set_parameter(&state.params.preamp_db, preamp);
            setter.end_set_parameter(&state.params.preamp_db);
        }
        let auto = ui
            .add(
                egui::Button::new(RichText::new("Auto").size(9.0))
                    .fill(theme.sunken)
                    .stroke(Stroke::new(1.0_f32, theme.border)),
            )
            .on_hover_text("Set headroom to cancel the largest correction boost");
        // egui exposes no accessible description, so the short description is
        // the placeholder, which screen readers read without a hover.
        auto.widget_info(|| egui::WidgetInfo {
            hint_text: Some("Cancels the largest correction boost".to_string()),
            ..egui::WidgetInfo::labeled(egui::Role::Button, true, "Auto headroom")
        });
        if auto.clicked() {
            let auto = (-snapshot.max_boost_db).clamp(-24.0, 12.0);
            setter.begin_set_parameter(&state.params.preamp_db);
            setter.set_parameter(&state.params.preamp_db, auto);
            setter.end_set_parameter(&state.params.preamp_db);
        }
    });

    ui.add_space(3.0);
    ui.horizontal(|ui| {
        overline(ui, "CLIP", theme);
        ui.add_space(4.0);
        let clipped = state.meter.is_clipped();
        let (clip_rect, _) = ui.allocate_exact_size(Vec2::splat(9.0), Sense::hover());
        ui.painter().circle_filled(
            clip_rect.center(),
            4.5,
            if clipped { theme.danger } else { theme.sunken },
        );
        ui.label(
            RichText::new(if clipped { "CLIP" } else { "OK" })
                .monospace()
                .size(9.0)
                .color(if clipped {
                    theme.danger
                } else {
                    theme.text_secondary
                }),
        );
        if clipped
            && ui
                .add(
                    egui::Button::new(RichText::new("Reset").size(9.0))
                        .fill(theme.sunken)
                        .stroke(Stroke::new(1.0_f32, theme.border)),
                )
                .clicked()
        {
            state.meter.clear_clip();
        }
    });
}

pub(super) fn draw_meter(ui: &mut egui::Ui, state: &mut EditorState, theme: &Theme, height: f32) {
    let (rect, _) = ui.allocate_exact_size(Vec2::new(18.0, height), Sense::hover());
    let (left, right) = state.meter.peaks();
    if ui.is_enabled() {
        state.meter_l = decay(state.meter_l, left);
        state.meter_r = decay(state.meter_r, right);
    }
    let painter = ui.painter();
    for (index, peak) in [state.meter_l, state.meter_r].iter().enumerate() {
        let bar = Rect::from_min_size(
            Pos2::new(rect.left() + index as f32 * 10.0, rect.top()),
            Vec2::new(7.0, rect.height()),
        );
        painter.rect_filled(bar, CornerRadius::same(2), theme.sunken);
        let db = if *peak > 0.0 {
            20.0 * peak.log10()
        } else {
            -60.0
        };
        let normalized = ((db + 60.0) / 60.0).clamp(0.0, 1.0);
        if normalized > 0.0 {
            let fill = Rect::from_min_max(
                Pos2::new(
                    bar.left() + 1.0,
                    bar.bottom() - (bar.height() - 2.0) * normalized,
                ),
                Pos2::new(bar.right() - 1.0, bar.bottom() - 1.0),
            );
            painter.rect_filled(
                fill,
                CornerRadius::same(1),
                if *peak > 1.0 {
                    theme.danger
                } else if db > -6.0 {
                    theme.warning
                } else {
                    theme.live
                },
            );
        }
    }
}

pub(super) fn decay(held: f32, current: f32) -> f32 {
    if current >= held {
        current
    } else {
        held * 0.90
    }
}

/// Trim change per arrow-key press on the focused output knob.
const KNOB_KEY_STEP_DB: f32 = 0.5;

/// The trim after one arrow-key step (`direction` is -1, 0 or +1), kept in the
/// trim's range.
pub(super) fn keyed_trim(value: f32, direction: f32) -> f32 {
    (value + direction * KNOB_KEY_STEP_DB).clamp(-24.0, 12.0)
}

pub(super) fn output_knob(
    ui: &mut egui::Ui,
    state: &EditorState,
    setter: &ParamSetter,
    theme: &Theme,
    compact: bool,
) -> bool {
    let size = if compact { 46.0 } else { 54.0 };
    let (rect, response) = ui.allocate_exact_size(Vec2::splat(size), Sense::click_and_drag());
    let value = state.params.output_trim_db.value();
    response.widget_info(|| egui::WidgetInfo::slider(true, f64::from(value), "Output trim"));
    let mut changed = false;
    if response.has_focus() {
        // Arrow keys step the trim while the knob has keyboard focus.
        let direction = ui.input(|input| {
            let up =
                input.key_pressed(egui::Key::ArrowUp) || input.key_pressed(egui::Key::ArrowRight);
            let down =
                input.key_pressed(egui::Key::ArrowDown) || input.key_pressed(egui::Key::ArrowLeft);
            match (up, down) {
                (true, false) => 1.0,
                (false, true) => -1.0,
                _ => 0.0,
            }
        });
        if direction != 0.0 {
            let next = keyed_trim(value, direction);
            setter.begin_set_parameter(&state.params.output_trim_db);
            setter.set_parameter(&state.params.output_trim_db, next);
            setter.end_set_parameter(&state.params.output_trim_db);
            changed = true;
        }
    }
    if response.dragged() {
        let delta = ui.input(|input| input.pointer.delta().y);
        if delta.abs() > 0.0 {
            let next = (value - delta * 0.2).clamp(-24.0, 12.0);
            setter.begin_set_parameter(&state.params.output_trim_db);
            setter.set_parameter(&state.params.output_trim_db, next);
            setter.end_set_parameter(&state.params.output_trim_db);
            changed = true;
        }
    }
    if response.double_clicked() {
        setter.begin_set_parameter(&state.params.output_trim_db);
        setter.set_parameter(&state.params.output_trim_db, 0.0);
        setter.end_set_parameter(&state.params.output_trim_db);
        changed = true;
    }

    let painter = ui.painter();
    let center = rect.center();
    let radius = size / 2.0 - 3.0;
    painter.circle_filled(center, radius, theme.sunken);
    painter.circle_stroke(center, radius, Stroke::new(1.0_f32, theme.border_strong));
    let normalized = ((value + 24.0) / 36.0).clamp(0.0, 1.0);
    let angle = (-135.0 + normalized * 270.0).to_radians();
    let pointer_end = center + Vec2::angled(angle) * (radius - 4.0);
    painter.line_segment([center, pointer_end], Stroke::new(2.0_f32, theme.accent));
    let mut arc = Vec::new();
    for step in 0..=24 {
        let angle = (-135.0 + (normalized * 270.0) * step as f32 / 24.0).to_radians();
        arc.push(center + Vec2::angled(angle) * (radius + 2.0));
    }
    if arc.len() > 1 {
        painter.add(egui::Shape::line(
            arc,
            Stroke::new(2.0_f32, theme.accent_focus),
        ));
    }
    changed
}
