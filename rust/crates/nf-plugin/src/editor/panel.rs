//! Panel, header and notice drawing.
#![allow(clippy::wildcard_imports)]

use super::*;

/// Longest time between two frames of an open editor.
const IDLE_REPAINT: std::time::Duration = std::time::Duration::from_millis(250);

pub(super) enum ProfileChoice {
    Stored,
    FollowDesktop,
    Fixed(String),
}

pub(super) fn draw_panel(
    ui: &mut egui::Ui,
    state: &mut EditorState,
    setter: &ParamSetter,
    snapshot: &EditorSnapshot,
) {
    let theme = Theme::resolve(state.appearance);
    // process() asks for frames, but a stopped host may not call it. Answers
    // from the worker and the desktop must still show.
    ui.ctx().request_repaint_after(IDLE_REPAINT);
    let window = ui.max_rect();
    let compact = window.width() < 700.0 || window.height() < 430.0;

    // Window glass: the base with a faint sheen toward the top edge.
    ui.painter().add(egui::Shape::mesh(gradient_mesh(
        window,
        0.0,
        crate::theme::mix(theme.base, Color32::WHITE, 0.035),
        theme.base,
    )));
    // Cards float on the window with an even gutter.
    let pad = if compact { 6.0 } else { 8.0 };
    let mut content = ui.new_child(
        egui::UiBuilder::new()
            .id_salt("nf-panel")
            .max_rect(window.shrink(pad))
            .layout(Layout::top_down(Align::Min)),
    );
    draw_panel_contents(&mut content, state, setter, snapshot, &theme, compact);
}

pub(super) fn draw_panel_contents(
    ui: &mut egui::Ui,
    state: &mut EditorState,
    setter: &ParamSetter,
    snapshot: &EditorSnapshot,
    theme: &Theme,
    compact: bool,
) {
    let width = ui.available_width();
    let height = ui.available_height();

    let header_height = if compact {
        COMPACT_HEADER_HEIGHT
    } else {
        HEADER_HEIGHT
    };
    draw_header(ui, state, setter, snapshot, theme, compact, header_height);

    // The desktop IPC status is authoritative while connected; the
    // active.json heuristic is only a fallback. This keeps the warning from
    // flickering when the file poll lags behind the user turning systemwide
    // correction off in Neutrafi.
    let systemwide_active =
        systemwide_active(state, snapshot) && changes_the_sound(state, snapshot);

    // At the minimum size there is only room for one banner. Keep the most
    // important one (error > double correction > rate mismatch) and let the
    // footer carry the rest instead of overflowing the panel.
    // A failed user action (profile choice, file load) is always shown; the
    // no-profile hint is the first notice to give way.
    let action_notice = state
        .action_notice
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
        .clone();
    let has_action = action_notice.is_some();
    let mut has_double_warning = systemwide_active;
    let mut has_mismatch = snapshot.status.sample_rate_mismatch;
    let mut has_error = snapshot.status.state == ProfileRuntimeState::Error;
    let mut has_no_profile = snapshot.status.state == ProfileRuntimeState::NoProfile;
    let max_notices = if compact { 1 } else { 2 };
    while has_action as usize
        + has_double_warning as usize
        + has_mismatch as usize
        + has_error as usize
        + has_no_profile as usize
        > max_notices
    {
        if has_no_profile {
            has_no_profile = false;
        } else if has_mismatch {
            has_mismatch = false;
        } else if has_double_warning {
            has_double_warning = false;
        } else {
            has_error = false;
        }
    }

    if let Some((title, body)) = &action_notice {
        draw_notice(ui, theme, NoticeKind::Danger, title, body, None);
    }

    let double_body = match state.ipc.snapshot().disable_error {
        Some(reason) => format!("Not disabled: {reason}"),
        None => "You are hearing two corrections. Turn one off. Correction stays on unless you bypass it.".to_string(),
    };
    if has_double_warning
        && draw_notice(
            ui,
            theme,
            NoticeKind::Warning,
            "Systemwide correction is also active",
            &double_body,
            Some("Disable systemwide"),
        )
    {
        // The banner's action is live when the desktop endpoint is connected.
        // Otherwise keep the instruction-only copy: the plugin never bypasses
        // itself and must not pretend it disabled something it cannot reach.
        if !state.ipc.request_disable_systemwide() {
            state.show_systemwide_help = true;
        }
    }
    if has_mismatch {
        let designed = snapshot
            .status
            .designed_sample_rate
            .unwrap_or(snapshot.sample_rate);
        let body = format!(
            "Profile built at {} kHz · host at {} kHz. Coefficients are recomputed; re-design it in Neutrafi for an exact match.",
            designed / 1000,
            snapshot.sample_rate / 1000
        );
        draw_notice(
            ui,
            theme,
            NoticeKind::Warning,
            "Sample-rate mismatch",
            &body,
            None,
        );
    }
    if has_error {
        draw_notice(
            ui,
            theme,
            NoticeKind::Danger,
            "Profile load failed",
            &snapshot.status.detail,
            None,
        );
    }
    if has_no_profile {
        draw_notice(
            ui,
            theme,
            NoticeKind::Neutral,
            "No desktop profile",
            &snapshot.status.detail,
            None,
        );
    }

    // Measure the controls without consuming space so the graph takes the slack.
    let bounds = Rect::from_min_size(ui.cursor().min, Vec2::new(width, height));
    let mut measuring = ui.new_child(
        egui::UiBuilder::new()
            .id_salt("controls-measure")
            .max_rect(bounds)
            .layout(Layout::top_down(Align::Min))
            .invisible(),
    );
    measuring.disable();
    let panel_height = draw_controls(&mut measuring, state, setter, snapshot, theme, compact);
    let chart_height =
        (ui.available_height() - panel_height - FOOTER_HEIGHT - 2.0 * ui.spacing().item_spacing.y)
            .max(0.0);
    draw_graph(ui, snapshot, theme, chart_height, compact);
    let actual_height = draw_controls(ui, state, setter, snapshot, theme, compact);
    let _ = actual_height;
    draw_footer(ui, state, snapshot, systemwide_active, theme);
}

pub(super) fn draw_header(
    ui: &mut egui::Ui,
    state: &mut EditorState,
    setter: &ParamSetter,
    snapshot: &EditorSnapshot,
    theme: &Theme,
    compact: bool,
    height: f32,
) {
    // Liquid Glass toolbar: floating capsules on the window glass, no bar.
    let (row, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), height), Sense::hover());
    let mut header = ui.new_child(
        egui::UiBuilder::new()
            .id_salt("nf-header")
            .max_rect(row)
            .layout(Layout::left_to_right(Align::Center)),
    );
    let ui = &mut header;
    ui.spacing_mut().item_spacing.x = if compact { 6.0 } else { 8.0 };

    glass_frame(
        ui,
        theme,
        255.0,
        Margin {
            left: 5,
            right: if compact { 5 } else { 14 },
            top: 4,
            bottom: 4,
        },
        true,
        |ui| {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 8.0;
                let size = if compact { 22.0 } else { 26.0 };
                let (mark_rect, _) = ui.allocate_exact_size(Vec2::splat(size), Sense::hover());
                paint_brand_mark(ui.painter(), mark_rect, theme);
                if !compact {
                    ui.vertical(|ui| {
                        ui.spacing_mut().item_spacing.y = 0.0;
                        // Wordmark: mono, capital N only.
                        ui.label(
                            RichText::new("Neutrafi")
                                .monospace()
                                .size(10.0)
                                .color(theme.text_secondary),
                        );
                        ui.label(
                            RichText::new("Monitor Correction")
                                .size(12.0)
                                .strong()
                                .color(theme.text),
                        );
                    });
                }
            });
        },
    );

    let mut choice = None;
    let mut load_file = false;
    let current = current_profile_label(state, snapshot);
    let picker = egui::ComboBox::from_id_salt("nf-profile-picker")
        .width(if compact { 138.0 } else { 176.0 })
        .selected_text(RichText::new(current).size(11.0).color(theme.text))
        .show_ui(ui, |ui| {
            if ui
                .selectable_label(
                    snapshot.status.selection.mode == ProfileMode::StoredCorrection,
                    "Stored correction",
                )
                .clicked()
            {
                choice = Some(ProfileChoice::Stored);
            }
            if ui
                .selectable_label(
                    snapshot.status.selection.mode == ProfileMode::FollowActiveDesktop,
                    "Follow desktop active",
                )
                .clicked()
            {
                choice = Some(ProfileChoice::FollowDesktop);
            }
            ui.separator();
            if snapshot.profiles.is_empty() {
                let empty = if state.ipc.is_connected() {
                    "No desktop profiles"
                } else {
                    "Neutrafi not connected"
                };
                ui.add_enabled(false, egui::Button::new(empty));
            }
            for profile in &snapshot.profiles {
                if ui
                    .selectable_label(
                        snapshot.status.profile_id.as_deref() == Some(profile.id.as_str()),
                        &profile.name,
                    )
                    .clicked()
                {
                    choice = Some(ProfileChoice::Fixed(profile.id.clone()));
                }
            }
            ui.separator();
            if ui.selectable_label(false, "Load file…").clicked() {
                load_file = true;
            }
        });
    let picker_open = picker.inner.is_some();
    if picker_open && !state.picker_open {
        state.control.list_profiles();
    }
    state.picker_open = picker_open;
    if let Some(choice) = choice {
        state.apply_profile_choice(choice);
    }
    if load_file {
        state.load_file_dialog();
    }

    // Correction capsule: switch, state and hold-to-bypass, like the
    // desktop toolbar's "Correction on" pill.
    glass_frame(
        ui,
        theme,
        255.0,
        Margin {
            left: 5,
            right: 5,
            top: 4,
            bottom: 4,
        },
        true,
        |ui| {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 7.0;
                let correction_on = state.params.correction_enabled.value();
                let switch = draw_switch(ui, correction_on, theme);
                if switch.clicked() {
                    setter.begin_set_parameter(&state.params.correction_enabled);
                    setter.set_parameter(&state.params.correction_enabled, !correction_on);
                    setter.end_set_parameter(&state.params.correction_enabled);
                }
                if compact {
                    ui.label(
                        RichText::new("Correction")
                            .size(9.0)
                            .color(theme.text_secondary),
                    );
                } else {
                    ui.label(
                        RichText::new(if correction_on {
                            "Correction on"
                        } else {
                            "Correction off"
                        })
                        .size(11.0)
                        .color(theme.text),
                    );
                }

                // The host's own control can end a latched bypass.
                if state.bypass_hold.latched && !state.params.bypass.value() {
                    state.bypass_hold.latched = false;
                    state.held_bypass = false;
                }
                let held = state.held_bypass;
                let glow = ui.painter().add(egui::Shape::Noop);
                let hold = ui.add(
                    egui::Button::new(
                        RichText::new("Hold to bypass")
                            .size(9.0)
                            .strong()
                            .color(if held { theme.warning } else { theme.text }),
                    )
                    .corner_radius(CornerRadius::same(255))
                    .fill(if held {
                        theme.warning_surface
                    } else {
                        theme.control
                    })
                    .stroke(Stroke::new(
                        1.0_f32,
                        if held { theme.warning } else { theme.border },
                    )),
                );
                if held {
                    ui.painter().set(
                        glow,
                        glow_shape(hold.rect, 255.0, theme.warning, theme.glow),
                    );
                }
                let hold = hold.on_hover_text("Hold to hear the original sound");
                drive_hold_bypass(ui, state, setter, &hold);
            });
        },
    );

    if !compact {
        draw_meter(ui, state, theme, 26.0);
        badge(
            ui,
            theme,
            &latency_text(snapshot.latency_samples, snapshot.sample_rate),
        );
    }

    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
        let size = if compact { 26.0 } else { 30.0 };
        if ui
            .add(
                egui::Button::new(RichText::new("Aa").size(11.0).strong().color(theme.text))
                    .corner_radius(CornerRadius::same(255))
                    .min_size(Vec2::splat(size))
                    .fill(theme.control)
                    .stroke(Stroke::new(1.0_f32, theme.border)),
            )
            .on_hover_text("Appearance: accent, contrast, light/dark")
            .clicked()
        {
            state.show_appearance = !state.show_appearance;
        }
    });
}

/// The Neutrafi mark: the white two-cycle sine on a near-black tile, with a cyan glow.
pub(super) fn paint_brand_mark(painter: &egui::Painter, rect: Rect, theme: &Theme) {
    let radius = (rect.width() * 0.2237).round().clamp(0.0, 255.0) as u8;
    painter.rect_filled(
        rect,
        CornerRadius::same(radius),
        Color32::from_rgb(0x0B, 0x0C, 0x0F),
    );
    painter.rect_stroke(
        rect,
        CornerRadius::same(radius),
        Stroke::new(1.0_f32, theme.highlight),
        StrokeKind::Inside,
    );
    let n = 48;
    let amp = rect.width() * 0.157;
    let points: Vec<Pos2> = (0..n)
        .map(|i| {
            let t = i as f32 / (n - 1) as f32;
            Pos2::new(
                rect.left() + rect.width() * (0.2 + 0.6 * t),
                rect.center().y - amp * (std::f32::consts::TAU * 2.0 * t).sin(),
            )
        })
        .collect();
    let w = (rect.width() * 0.065).max(1.2);
    painter.add(egui::Shape::line(
        points.clone(),
        Stroke::new(
            w * 2.8,
            Color32::from_rgba_unmultiplied(0x38, 0xBD, 0xF8, 70),
        ),
    ));
    painter.add(egui::Shape::line(
        points,
        Stroke::new(w, Color32::from_rgb(0xF1, 0xF5, 0xFB)),
    ));
}

/// Double-correction detection. While the desktop IPC endpoint is connected
/// its status wins; otherwise the plugin keeps the conservative `active.json`
/// heuristic. The plugin never silently bypasses itself either way.
pub(super) fn systemwide_active(state: &EditorState, snapshot: &EditorSnapshot) -> bool {
    state
        .ipc
        .snapshot()
        .systemwide_correction_active()
        .unwrap_or(snapshot.status.systemwide_correction)
}

/// Whether this plugin corrects anything now. Without that there is no second
/// correction to warn about.
fn changes_the_sound(state: &EditorState, snapshot: &EditorSnapshot) -> bool {
    state.params.correction_enabled.value()
        && !state.params.bypass.value()
        && (snapshot.latency_samples > 0 || snapshot.result_db.iter().any(|gain| gain.abs() >= 0.1))
}

pub(super) fn current_profile_label(state: &EditorState, snapshot: &EditorSnapshot) -> String {
    match snapshot.status.selection.mode {
        ProfileMode::StoredCorrection => state
            .params
            .correction_file_name()
            .unwrap_or_else(|| "Stored correction".to_string()),
        ProfileMode::FollowActiveDesktop => {
            snapshot.status.profile_name.clone().unwrap_or_else(|| {
                if state.ipc.is_connected() {
                    "Desktop active".to_string()
                } else {
                    "Neutrafi not connected".to_string()
                }
            })
        }
        ProfileMode::Fixed => snapshot
            .status
            .profile_name
            .clone()
            .or_else(|| snapshot.status.profile_id.clone())
            .unwrap_or_else(|| "Select profile".to_string()),
    }
}

pub(super) fn draw_notice(
    ui: &mut egui::Ui,
    theme: &Theme,
    kind: NoticeKind,
    title: &str,
    body: &str,
    action: Option<&str>,
) -> bool {
    let (surface, ink) = match kind {
        NoticeKind::Warning => (theme.warning_surface, theme.warning),
        NoticeKind::Danger => (theme.danger_surface, theme.danger),
        NoticeKind::Neutral => (theme.control, theme.text_secondary),
    };
    let mut clicked = false;
    // Status-tinted glass strip (the desktop popover's room strip).
    let background = ui.painter().add(egui::Shape::Noop);
    let inner = Frame::new()
        .inner_margin(Margin::symmetric(12, 6))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.set_height(NOTICE_HEIGHT - 12.0);
            ui.horizontal_centered(|ui| {
                let (dot_rect, _) = ui.allocate_exact_size(Vec2::splat(10.0), Sense::hover());
                ui.painter().add(glow_shape(
                    Rect::from_center_size(dot_rect.center(), Vec2::splat(7.0)),
                    255.0,
                    ink,
                    theme.glow,
                ));
                ui.painter().circle_filled(dot_rect.center(), 3.5, ink);
                ui.vertical(|ui| {
                    ui.spacing_mut().item_spacing.y = 1.0;
                    ui.label(RichText::new(title).size(10.5).strong().color(theme.text));
                    ui.label(RichText::new(body).size(9.0).color(theme.text_secondary));
                });
                if let Some(action) = action {
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if primary_button(ui, theme, action, 9.5).clicked() {
                            clicked = true;
                        }
                    });
                }
            });
        });
    let rect = inner.response.rect;
    let mut shapes = glass_shapes(
        rect,
        14.0,
        crate::theme::mix(surface, ink, 0.07),
        surface,
        theme,
        false,
    );
    // Tinted rim instead of the neutral one.
    shapes.push(egui::Shape::rect_stroke(
        rect,
        CornerRadius::same(14),
        Stroke::new(1.0_f32, crate::theme::mix(surface, ink, 0.32)),
        StrokeKind::Inside,
    ));
    ui.painter().set(background, egui::Shape::Vec(shapes));
    ui.add_space(6.0);
    clicked
}

/// Accent-filled capsule for the one primary action in a view. The label
/// uses `accent_fg`, which the theme keeps at 4.5:1 on the accent.
pub(super) fn primary_button(ui: &mut egui::Ui, theme: &Theme, label: &str, size: f32) -> Response {
    let glow = ui.painter().add(egui::Shape::Noop);
    let response = ui.add(
        egui::Button::new(
            RichText::new(label)
                .size(size)
                .strong()
                .color(theme.accent_fg),
        )
        .corner_radius(CornerRadius::same(255))
        .fill(theme.accent)
        .stroke(Stroke::new(1.0_f32, theme.accent_hi)),
    );
    ui.painter().set(
        glow,
        glow_shape(response.rect, 255.0, theme.accent, theme.glow),
    );
    response
}
