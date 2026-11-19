//! The single-panel plugin editor.
//!
//! Layout follows `design/figcraft/pages/100-plugin.mjs` (decision 12, single
//! panel): header with profile, Correction and hold-to-bypass; the response
//! graph as the hero; one metadata/control panel; and a footer that names the
//! formats. The window is resizable with a 600×360 minimum.
//!
//! Threading contract: the editor reads host parameters and the worker-built
//! [`EditorSnapshot`], and writes parameters through `ParamSetter`. It never
//! touches the audio bank. The audio thread only reads parameter atomics and
//! the triple buffer; the editor's profile/target changes go through the
//! worker's lock-free command channel.

use std::sync::{Arc, Mutex};

use nih_plug::prelude::*;
use nih_plug_egui::egui::{
    self, Align, Align2, Color32, CornerRadius, FontFamily, FontId, Frame, Layout, Margin, Pos2,
    Rect, Response, RichText, Sense, Stroke, StrokeKind, Vec2,
};
use nih_plug_egui::{create_egui_editor, resizable_window::ResizableWindow, EguiState};

use crate::params::{LatencyMode, PluginParams};
use crate::processor::MeterState;
use crate::profile::{ProfileMode, ProfileRuntimeState, ProfileSelection, ProfileUpdateHandle};
use crate::snapshot::EditorSnapshot;
use crate::target::TargetMode;
use crate::theme::{AccentPreset, AppearanceSettings, Theme, ThemeMode};

/// Minimum width (decision 12: collapse below this is out of scope for v1).
pub const MIN_WIDTH: f32 = 600.0;
/// Minimum height.
pub const MIN_HEIGHT: f32 = 360.0;

const HEADER_HEIGHT: f32 = 56.0;
const COMPACT_HEADER_HEIGHT: f32 = 44.0;
const FOOTER_HEIGHT: f32 = 22.0;
const NOTICE_HEIGHT: f32 = 38.0;

#[derive(Clone, Copy)]
enum NoticeKind {
    Warning,
    Danger,
}

/// Create the nih-plug editor.
pub fn create_editor(
    params: Arc<PluginParams>,
    snapshot: Arc<Mutex<EditorSnapshot>>,
    control: ProfileUpdateHandle,
    sample_rate: u32,
    meter: Arc<MeterState>,
) -> Option<Box<dyn Editor>> {
    let egui_state = Arc::clone(&params.editor_state);
    let appearance = params.appearance();
    let params_target_mode = params.target_mode.value();
    let state = EditorState {
        params,
        snapshot,
        control,
        meter,
        egui_state,
        sample_rate,
        applied_appearance: appearance,
        appearance,
        meter_l: 0.0,
        meter_r: 0.0,
        held_bypass: false,
        previous_bypass: false,
        show_appearance: false,
        show_systemwide_help: false,
        target_mode_ui: params_target_mode,
    };

    create_egui_editor(
        state.egui_state.clone(),
        state,
        |ctx, state| {
            state.apply_style(ctx);
        },
        |ctx, setter, state| {
            state.apply_style_if_needed(ctx);
            let snapshot = match state.snapshot.lock() {
                Ok(guard) => guard.clone(),
                Err(poisoned) => poisoned.into_inner().clone(),
            };
            state.sample_rate = snapshot.sample_rate;
            let egui_state = Arc::clone(&state.egui_state);
            ResizableWindow::new("nf-plugin-editor")
                .min_size(Vec2::new(MIN_WIDTH, MIN_HEIGHT))
                .show(ctx, &egui_state, |ui| {
                    draw_panel(ui, state, setter, &snapshot);
                });

            if state.show_appearance {
                draw_appearance_window(ctx, state);
            }
            if state.show_systemwide_help {
                draw_systemwide_help(ctx, state);
            }
        },
    )
}

struct EditorState {
    params: Arc<PluginParams>,
    snapshot: Arc<Mutex<EditorSnapshot>>,
    control: ProfileUpdateHandle,
    meter: Arc<MeterState>,
    egui_state: Arc<EguiState>,
    sample_rate: u32,
    applied_appearance: AppearanceSettings,
    appearance: AppearanceSettings,
    meter_l: f32,
    meter_r: f32,
    held_bypass: bool,
    previous_bypass: bool,
    show_appearance: bool,
    show_systemwide_help: bool,
    /// Last target mode drawn by the editor. Kept in the UI state so the
    /// picker updates on the same frame as the click instead of waiting for
    /// the worker snapshot.
    target_mode_ui: TargetMode,
}

impl EditorState {
    fn apply_style_if_needed(&mut self, ctx: &egui::Context) {
        let appearance = self.params.appearance();
        self.appearance = appearance;
        if appearance != self.applied_appearance {
            self.applied_appearance = appearance;
            self.apply_style(ctx);
        }
    }

    fn apply_style(&self, ctx: &egui::Context) {
        let theme = Theme::resolve(self.appearance);
        let mut style = (*ctx.style()).clone();
        style.text_styles.insert(
            egui::TextStyle::Heading,
            FontId::new(16.0, FontFamily::Proportional),
        );
        style.text_styles.insert(
            egui::TextStyle::Body,
            FontId::new(12.0, FontFamily::Proportional),
        );
        style.text_styles.insert(
            egui::TextStyle::Button,
            FontId::new(11.0, FontFamily::Proportional),
        );
        style.text_styles.insert(
            egui::TextStyle::Small,
            FontId::new(10.0, FontFamily::Proportional),
        );
        style.text_styles.insert(
            egui::TextStyle::Monospace,
            FontId::new(10.5, FontFamily::Monospace),
        );
        style.spacing.item_spacing = Vec2::new(8.0, 5.0);
        style.spacing.button_padding = Vec2::new(8.0, 4.0);
        style.spacing.slider_width = 120.0;

        let mut visuals = match theme.mode {
            ThemeMode::Light => egui::Visuals::light(),
            ThemeMode::Dark => egui::Visuals::dark(),
        };
        visuals.panel_fill = theme.base;
        visuals.window_fill = theme.raised;
        visuals.extreme_bg_color = theme.sunken;
        visuals.faint_bg_color = theme.raised;
        visuals.override_text_color = Some(theme.text);
        visuals.hyperlink_color = theme.accent;
        visuals.window_stroke = Stroke::new(1.0_f32, theme.border);
        visuals.widgets.noninteractive.bg_fill = theme.raised;
        visuals.widgets.noninteractive.bg_stroke = Stroke::new(1.0_f32, theme.border);
        visuals.widgets.noninteractive.fg_stroke = Stroke::new(1.0_f32, theme.text_secondary);
        visuals.widgets.inactive.bg_fill = theme.sunken;
        visuals.widgets.inactive.bg_stroke = Stroke::new(1.0_f32, theme.border);
        visuals.widgets.inactive.fg_stroke = Stroke::new(1.0_f32, theme.text);
        visuals.widgets.hovered.bg_fill = theme.accent_subtle;
        visuals.widgets.hovered.bg_stroke = Stroke::new(1.0_f32, theme.accent);
        visuals.widgets.hovered.fg_stroke = Stroke::new(1.0_f32, theme.accent_subtle_fg);
        visuals.widgets.active.bg_fill = theme.accent_subtle;
        visuals.widgets.active.bg_stroke = Stroke::new(1.0_f32, theme.accent);
        visuals.widgets.active.fg_stroke = Stroke::new(1.0_f32, theme.accent_subtle_fg);
        visuals.selection.bg_fill = theme.accent_subtle;
        visuals.selection.stroke = Stroke::new(1.0_f32, theme.accent_focus);
        style.visuals = visuals;

        ctx.set_style(style);
    }

    fn set_appearance(&mut self, appearance: AppearanceSettings) {
        self.params.set_appearance(appearance);
        self.appearance = appearance.clamped();
        // Leave `applied_appearance` stale so `apply_style_if_needed()` applies
        // the new tokens on the next frame.
    }

    fn reload_worker(&self) {
        if !self.control.reload() {
            // The worker is not running yet (or has stopped). `initialize()`
            // builds the request from the current params, so this is not fatal.
            nih_plug::log::warn!(
                "Neutrafi Monitor Correction: profile worker is not running; \
                 the change will apply on the next initialize"
            );
        }
    }

    fn apply_profile_choice(&mut self, choice: ProfileChoice) {
        let selection = match choice {
            ProfileChoice::Stored => ProfileSelection::default(),
            ProfileChoice::FollowDesktop => ProfileSelection {
                mode: ProfileMode::FollowActiveDesktop,
                profile_id: None,
            },
            ProfileChoice::Fixed(id) => ProfileSelection {
                mode: ProfileMode::Fixed,
                profile_id: Some(id),
            },
        };
        if let Err(error) = self.params.set_profile_selection(&selection) {
            nih_plug::log::error!(
                "Neutrafi Monitor Correction: could not store the profile selection: {error}"
            );
            return;
        }
        self.reload_worker();
    }
}

enum ProfileChoice {
    Stored,
    FollowDesktop,
    Fixed(String),
}

fn draw_panel(
    ui: &mut egui::Ui,
    state: &mut EditorState,
    setter: &ParamSetter,
    snapshot: &EditorSnapshot,
) {
    let theme = Theme::resolve(state.appearance);
    let width = ui.available_width();
    let height = ui.available_height();
    let compact = width < 700.0 || height < 430.0;

    ui.painter()
        .rect_filled(ui.max_rect(), CornerRadius::ZERO, theme.base);

    let header_height = if compact {
        COMPACT_HEADER_HEIGHT
    } else {
        HEADER_HEIGHT
    };
    draw_header(ui, state, setter, snapshot, &theme, compact, header_height);

    // At the minimum size there is only room for one banner. Keep the most
    // important one (error > double correction > rate mismatch) and let the
    // footer carry the rest instead of overflowing the panel.
    let mut has_double_warning = snapshot.status.systemwide_correction;
    let mut has_mismatch = snapshot.status.sample_rate_mismatch;
    let mut has_error = snapshot.status.state == ProfileRuntimeState::Error;
    let max_notices = if compact { 1 } else { 2 };
    while has_double_warning as usize + has_mismatch as usize + has_error as usize > max_notices {
        if has_mismatch {
            has_mismatch = false;
        } else if has_double_warning {
            has_double_warning = false;
        } else {
            has_error = false;
        }
    }
    let notice_count = has_double_warning as usize + has_mismatch as usize + has_error as usize;
    let notices_height = notice_count as f32 * (NOTICE_HEIGHT + 6.0);

    if has_double_warning
        && draw_notice(
            ui,
            &theme,
            NoticeKind::Warning,
            "Systemwide correction is also active",
            "You are hearing two corrections. Turn one off; the plugin is never silently bypassed.",
            Some("Disable systemwide"),
        )
    {
        state.show_systemwide_help = true;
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
            &theme,
            NoticeKind::Warning,
            "Sample-rate mismatch",
            &body,
            None,
        );
    }
    if has_error {
        draw_notice(
            ui,
            &theme,
            NoticeKind::Danger,
            "Profile load failed",
            &snapshot.status.detail,
            None,
        );
    }

    let panel_height = if compact { 160.0 } else { 182.0 };
    let chart_height =
        (height - header_height - notices_height - panel_height - FOOTER_HEIGHT - 26.0).max(72.0);
    draw_graph(ui, snapshot, &theme, chart_height, compact);
    draw_controls(ui, state, setter, snapshot, &theme, compact, panel_height);
    draw_footer(ui, snapshot, &theme);
}

fn draw_header(
    ui: &mut egui::Ui,
    state: &mut EditorState,
    setter: &ParamSetter,
    snapshot: &EditorSnapshot,
    theme: &Theme,
    compact: bool,
    height: f32,
) {
    Frame::new()
        .fill(theme.raised)
        .stroke(Stroke::new(1.0_f32, theme.border))
        .inner_margin(Margin::symmetric(12, 0))
        .show(ui, |ui| {
            ui.set_height(height);
            ui.horizontal_centered(|ui| {
                let (mark_rect, _) = ui.allocate_exact_size(
                    Vec2::splat(if compact { 20.0 } else { 24.0 }),
                    Sense::hover(),
                );
                let painter = ui.painter();
                painter.circle_filled(mark_rect.center(), mark_rect.width() / 2.0, theme.accent);
                painter.text(
                    mark_rect.center(),
                    Align2::CENTER_CENTER,
                    "O",
                    FontId::new(if compact { 11.0 } else { 13.0 }, FontFamily::Proportional),
                    theme.accent_fg,
                );
                if !compact {
                    ui.vertical(|ui| {
                        overline(ui, "NEUTRAFI", theme);
                        ui.add_space(2.0);
                        ui.label(
                            RichText::new("Monitor Correction")
                                .size(12.0)
                                .strong()
                                .color(theme.text),
                        );
                    });
                }

                ui.add_space(if compact { 8.0 } else { 14.0 });
                let mut choice = None;
                let current = current_profile_label(snapshot);
                egui::ComboBox::from_id_salt("nf-profile-picker")
                    .width(if compact { 142.0 } else { 190.0 })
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
                            ui.add_enabled(false, egui::Button::new("No desktop profiles"));
                        }
                        for profile in &snapshot.profiles {
                            if ui
                                .selectable_label(
                                    snapshot.status.profile_id.as_deref()
                                        == Some(profile.id.as_str()),
                                    &profile.name,
                                )
                                .clicked()
                            {
                                choice = Some(ProfileChoice::Fixed(profile.id.clone()));
                            }
                        }
                    });
                if let Some(choice) = choice {
                    state.apply_profile_choice(choice);
                }

                ui.add_space(6.0);
                let correction_on = state.params.correction_enabled.value();
                let switch = draw_switch(ui, correction_on, theme);
                if switch.clicked() {
                    setter.begin_set_parameter(&state.params.correction_enabled);
                    setter.set_parameter(&state.params.correction_enabled, !correction_on);
                    setter.end_set_parameter(&state.params.correction_enabled);
                }
                if compact {
                    ui.label(
                        RichText::new("CORR")
                            .monospace()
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
                        .size(10.0)
                        .color(theme.text_secondary),
                    );
                }

                let hold = ui.add(
                    egui::Button::new(RichText::new("HOLD").size(9.0).strong())
                        .fill(if state.held_bypass {
                            theme.warning_surface
                        } else {
                            theme.sunken
                        })
                        .stroke(Stroke::new(
                            1.0_f32,
                            if state.held_bypass {
                                theme.warning
                            } else {
                                theme.border
                            },
                        )),
                );
                let hold = hold.on_hover_text("Hold to bypass correction (A/B)");
                if hold.is_pointer_button_down_on() && !state.held_bypass {
                    state.held_bypass = true;
                    state.previous_bypass = state.params.bypass.value();
                    setter.begin_set_parameter(&state.params.bypass);
                    setter.set_parameter(&state.params.bypass, true);
                    setter.end_set_parameter(&state.params.bypass);
                } else if state.held_bypass && !hold.is_pointer_button_down_on() {
                    setter.begin_set_parameter(&state.params.bypass);
                    setter.set_parameter(&state.params.bypass, state.previous_bypass);
                    setter.end_set_parameter(&state.params.bypass);
                    state.held_bypass = false;
                }

                if !compact {
                    ui.add_space(4.0);
                    draw_meter(ui, state, theme, 28.0);
                    let latency_ms = state.params.latency_mode.value().latency_samples() as f32
                        / snapshot.sample_rate.max(1) as f32
                        * 1000.0;
                    badge(
                        ui,
                        theme,
                        &format!(
                            "{:.1} ms · {:.1} k",
                            latency_ms,
                            snapshot.sample_rate as f32 / 1000.0
                        ),
                    );
                }

                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if ui
                        .add(
                            egui::Button::new(RichText::new("Aa").size(11.0).strong())
                                .fill(theme.sunken)
                                .stroke(Stroke::new(1.0_f32, theme.border)),
                        )
                        .on_hover_text("Appearance: accent, contrast, light/dark")
                        .clicked()
                    {
                        state.show_appearance = !state.show_appearance;
                    }
                });
            });
        });
}

fn current_profile_label(snapshot: &EditorSnapshot) -> String {
    match snapshot.status.selection.mode {
        ProfileMode::StoredCorrection => "Stored correction".to_string(),
        ProfileMode::FollowActiveDesktop => snapshot
            .status
            .profile_name
            .clone()
            .unwrap_or_else(|| "Desktop active".to_string()),
        ProfileMode::Fixed => snapshot
            .status
            .profile_name
            .clone()
            .or_else(|| snapshot.status.profile_id.clone())
            .unwrap_or_else(|| "Select profile".to_string()),
    }
}

fn draw_notice(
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
    };
    let mut clicked = false;
    Frame::new()
        .fill(surface)
        .stroke(Stroke::new(1.0_f32, theme.border))
        .corner_radius(CornerRadius::same(8))
        .inner_margin(Margin::symmetric(10, 6))
        .show(ui, |ui| {
            ui.set_height(NOTICE_HEIGHT - 12.0);
            ui.horizontal_centered(|ui| {
                let (dot_rect, _) = ui.allocate_exact_size(Vec2::splat(8.0), Sense::hover());
                ui.painter().circle_filled(dot_rect.center(), 4.0, ink);
                ui.vertical(|ui| {
                    ui.label(RichText::new(title).size(10.0).strong().color(theme.text));
                    ui.label(RichText::new(body).size(9.0).color(theme.text_secondary));
                });
                if let Some(action) = action {
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if ui
                            .add(
                                egui::Button::new(RichText::new(action).size(9.0).strong())
                                    .fill(theme.accent)
                                    .stroke(Stroke::new(1.0_f32, theme.accent)),
                            )
                            .clicked()
                        {
                            clicked = true;
                        }
                    });
                }
            });
        });
    ui.add_space(6.0);
    clicked
}

fn draw_graph(
    ui: &mut egui::Ui,
    snapshot: &EditorSnapshot,
    theme: &Theme,
    height: f32,
    compact: bool,
) {
    let width = ui.available_width();
    let (rect, _) = ui.allocate_exact_size(Vec2::new(width, height), Sense::hover());
    let painter = ui.painter_at(rect);
    painter.rect_filled(rect, CornerRadius::same(10), theme.chart_canvas);
    painter.rect_stroke(
        rect,
        CornerRadius::same(10),
        Stroke::new(1.0_f32, theme.border),
        StrokeKind::Inside,
    );

    let left = if compact { 30.0 } else { 38.0 };
    let plot = Rect::from_min_max(
        Pos2::new(rect.left() + left, rect.top() + 20.0),
        Pos2::new(rect.right() - 16.0, rect.bottom() - 20.0),
    );

    let max_abs = snapshot
        .correction_db
        .iter()
        .chain(snapshot.target_db.iter())
        .chain(snapshot.result_db.iter())
        .fold(3.0_f32, |value, sample| value.max(sample.abs()))
        .ceil();
    let y_max = max_abs.clamp(6.0, 24.0);
    let scale = GraphScale { plot, y_max };
    let x_for = |frequency: f32| scale.x(frequency);
    let y_for = |db: f32| scale.y(db);

    // Grid.
    for frequency in [
        20.0_f32, 50.0, 100.0, 200.0, 500.0, 1_000.0, 2_000.0, 5_000.0, 10_000.0, 20_000.0,
    ] {
        let x = x_for(frequency);
        let major = matches!(frequency, 100.0 | 1_000.0 | 10_000.0);
        painter.line_segment(
            [Pos2::new(x, plot.top()), Pos2::new(x, plot.bottom())],
            Stroke::new(
                1.0_f32,
                if major {
                    theme.grid_major
                } else {
                    theme.grid_minor
                },
            ),
        );
    }
    for step in [-2.0_f32, -1.0, 0.0, 1.0, 2.0] {
        let db = step * y_max / 2.0;
        let y = y_for(db);
        painter.line_segment(
            [Pos2::new(plot.left(), y), Pos2::new(plot.right(), y)],
            Stroke::new(
                if step == 0.0 { 1.2_f32 } else { 1.0_f32 },
                if step == 0.0 {
                    theme.axis_line
                } else {
                    theme.grid_minor
                },
            ),
        );
        painter.text(
            Pos2::new(plot.left() - 6.0, y),
            Align2::RIGHT_CENTER,
            if step == 0.0 {
                "0".to_string()
            } else {
                format!("{db:+.0}")
            },
            FontId::new(8.0, FontFamily::Monospace),
            theme.axis_label,
        );
    }

    for (frequency, label) in [
        (20.0_f32, "20"),
        (100.0, "100"),
        (1_000.0, "1k"),
        (10_000.0, "10k"),
        (20_000.0, "20k"),
    ] {
        painter.text(
            Pos2::new(x_for(frequency), plot.bottom() + 5.0),
            Align2::CENTER_TOP,
            label,
            FontId::new(8.0, FontFamily::Monospace),
            theme.axis_label,
        );
    }
    painter.text(
        Pos2::new(plot.left(), rect.top() + 5.0),
        Align2::LEFT_TOP,
        "dB",
        FontId::new(8.0, FontFamily::Monospace),
        theme.axis_label,
    );

    if !snapshot.has_curve_data() && snapshot.result_db.iter().all(|value| *value == 0.0) {
        let card = Rect::from_center_size(
            plot.center(),
            Vec2::new((plot.width() - 40.0).min(380.0), 84.0),
        );
        painter.rect_filled(card, CornerRadius::same(8), theme.overlay);
        painter.rect_stroke(
            card,
            CornerRadius::same(8),
            Stroke::new(1.0_f32, theme.border),
            StrokeKind::Inside,
        );
        painter.text(
            Pos2::new(card.left() + 14.0, card.top() + 12.0),
            Align2::LEFT_TOP,
            "No profile selected",
            FontId::new(12.0, FontFamily::Proportional),
            theme.text,
        );
        painter.text(
            Pos2::new(card.left() + 14.0, card.top() + 32.0),
            Align2::LEFT_TOP,
            "Choose a desktop profile above, or keep the stored correction.",
            FontId::new(9.0, FontFamily::Proportional),
            theme.text_secondary,
        );
        return;
    }

    // Target tolerance band (the product's ±2.4 dB guide in the design page).
    if snapshot.target_db.iter().any(|value| value.abs() > 0.01) {
        let mut band = Vec::with_capacity(snapshot.target_db.len() * 2);
        for (index, value) in snapshot.target_db.iter().enumerate() {
            band.push(Pos2::new(
                x_for(snapshot.frequencies[index]),
                y_for(value + 2.4),
            ));
        }
        for (index, value) in snapshot.target_db.iter().enumerate().rev() {
            band.push(Pos2::new(
                x_for(snapshot.frequencies[index]),
                y_for(value - 2.4),
            ));
        }
        painter.add(egui::Shape::convex_polygon(
            band,
            theme.series_band,
            Stroke::NONE,
        ));
    }

    paint_curve(
        &painter,
        &snapshot.frequencies,
        &snapshot.correction_db,
        &scale,
        theme.series_correction,
        1.2,
        false,
    );
    paint_curve(
        &painter,
        &snapshot.frequencies,
        &snapshot.target_db,
        &scale,
        theme.series_target,
        1.3,
        true,
    );
    paint_curve(
        &painter,
        &snapshot.frequencies,
        &snapshot.result_db,
        &scale,
        theme.series_result,
        2.3,
        false,
    );

    // Legend and target label.
    let legend_y = rect.top() + 8.0;
    let mut legend_x = plot.left() + 2.0;
    for (label, color, dashed) in [
        ("Correction", theme.series_correction, false),
        ("Target", theme.series_target, true),
        ("Result", theme.series_result, false),
    ] {
        let end = Pos2::new(legend_x + 16.0, legend_y + 4.0);
        if dashed {
            painter.add(egui::Shape::dashed_line(
                &[Pos2::new(legend_x, legend_y + 4.0), end],
                Stroke::new(1.3_f32, color),
                3.0,
                2.0,
            ));
        } else {
            painter.line_segment(
                [Pos2::new(legend_x, legend_y + 4.0), end],
                Stroke::new(1.6_f32, color),
            );
        }
        painter.text(
            Pos2::new(legend_x + 20.0, legend_y + 4.0),
            Align2::LEFT_CENTER,
            label,
            FontId::new(8.0, FontFamily::Proportional),
            theme.text_secondary,
        );
        legend_x += 20.0 + label.len() as f32 * 4.6 + 8.0;
    }
    painter.text(
        Pos2::new(rect.right() - 12.0, legend_y + 4.0),
        Align2::RIGHT_CENTER,
        format!("{} · correction + target", snapshot.target_label),
        FontId::new(8.0, FontFamily::Monospace),
        theme.text_tertiary,
    );
}

struct GraphScale {
    plot: Rect,
    y_max: f32,
}

impl GraphScale {
    fn x(&self, frequency: f32) -> f32 {
        let log_min = 20.0_f32.log10();
        let log_max = 20_000.0_f32.log10();
        self.plot.left() + (frequency.log10() - log_min) / (log_max - log_min) * self.plot.width()
    }

    fn y(&self, db: f32) -> f32 {
        self.plot.center().y - (db / self.y_max).clamp(-1.0, 1.0) * self.plot.height() / 2.0
    }
}

fn paint_curve(
    painter: &egui::Painter,
    frequencies: &[f32],
    values: &[f32],
    scale: &GraphScale,
    color: Color32,
    width: f32,
    dashed: bool,
) {
    if values.len() < 2 || frequencies.len() < values.len() {
        return;
    }
    let points: Vec<Pos2> = values
        .iter()
        .enumerate()
        .map(|(index, value)| Pos2::new(scale.x(frequencies[index]), scale.y(*value)))
        .collect();
    if dashed {
        painter.add(egui::Shape::dashed_line(
            &points,
            Stroke::new(width, color),
            4.0,
            3.0,
        ));
    } else {
        painter.add(egui::Shape::line(points, Stroke::new(width, color)));
    }
}

fn draw_controls(
    ui: &mut egui::Ui,
    state: &mut EditorState,
    setter: &ParamSetter,
    snapshot: &EditorSnapshot,
    theme: &Theme,
    compact: bool,
    panel_height: f32,
) {
    Frame::new()
        .fill(theme.raised)
        .stroke(Stroke::new(1.0_f32, theme.border))
        .corner_radius(CornerRadius::same(10))
        .inner_margin(Margin::symmetric(12, 8))
        .show(ui, |ui| {
            ui.set_height(panel_height - 16.0);
            ui.horizontal_top(|ui| {
                let available = ui.available_width();
                let left_width = if compact {
                    available - 170.0
                } else {
                    available * 0.64
                };
                ui.allocate_ui_with_layout(
                    Vec2::new(left_width.max(200.0), panel_height - 16.0),
                    Layout::top_down(Align::Min),
                    |ui| {
                        let mut changed = false;
                        let current_mode = state.target_mode_ui;
                        ui.horizontal(|ui| {
                            overline(ui, "TARGET", theme);
                            let mut selected = current_mode;
                            egui::ComboBox::from_id_salt("nf-target-picker")
                                .width(112.0)
                                .selected_text(RichText::new(selected.label()).size(10.0))
                                .show_ui(ui, |ui| {
                                    for mode in [
                                        TargetMode::Profile,
                                        TargetMode::Preference,
                                        TargetMode::Flat,
                                        TargetMode::Custom,
                                    ] {
                                        if ui.selectable_label(selected == mode, mode.label()).clicked() {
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
                                .size(8.5)
                                .color(theme.text_tertiary),
                            );
                        }

                        ui.add_space(2.0);
                        ui.horizontal(|ui| {
                            overline(ui, "MONITOR", theme);
                            changed |= param_slider(
                                ui,
                                setter,
                                &state.params.dry_wet,
                                "Strength",
                                0.0..=100.0,
                                " %",
                            );
                        });
                        ui.horizontal(|ui| {
                            overline(ui, "LATENCY", theme);
                            let mut mode = state.params.latency_mode.value();
                            egui::ComboBox::from_id_salt("nf-latency-picker")
                                .width(104.0)
                                .selected_text(RichText::new(latency_label(mode)).size(10.0))
                                .show_ui(ui, |ui| {
                                    for candidate in [
                                        LatencyMode::ZeroLatency,
                                        LatencyMode::Balanced,
                                        LatencyMode::LinearPhase,
                                    ] {
                                        if ui
                                            .selectable_label(mode == candidate, latency_label(candidate))
                                            .clicked()
                                        {
                                            mode = candidate;
                                        }
                                    }
                                });
                            if mode != state.params.latency_mode.value() {
                                setter.begin_set_parameter(&state.params.latency_mode);
                                setter.set_parameter(&state.params.latency_mode, mode);
                                setter.end_set_parameter(&state.params.latency_mode);
                            }
                            if !mode.is_implemented() {
                                ui.label(
                                    RichText::new("reserved · zero-latency engine")
                                        .size(8.0)
                                        .color(theme.warning),
                                );
                            }
                        });

                        if changed {
                            state.reload_worker();
                        }
                    },
                );

                ui.add_space(10.0);
                ui.vertical(|ui| {
                    overline(ui, "OUTPUT TRIM", theme);
                    let trim_changed = output_knob(ui, state, setter, theme, compact);
                    if trim_changed {
                        // Trim is an audio parameter; no worker reload needed.
                    }
                    ui.add_space(2.0);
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

                    ui.add_space(4.0);
                    ui.horizontal(|ui| {
                        overline(ui, "HEADROOM", theme);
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
                        if ui
                            .add(
                                egui::Button::new(RichText::new("Auto").size(9.0))
                                    .fill(theme.sunken)
                                    .stroke(Stroke::new(1.0_f32, theme.border)),
                            )
                            .on_hover_text("Set headroom to cancel the largest correction boost")
                            .clicked()
                        {
                            let auto = (-snapshot.max_boost_db).clamp(-24.0, 12.0);
                            setter.begin_set_parameter(&state.params.preamp_db);
                            setter.set_parameter(&state.params.preamp_db, auto);
                            setter.end_set_parameter(&state.params.preamp_db);
                        }
                    });

                    ui.add_space(3.0);
                    ui.horizontal(|ui| {
                        overline(ui, "CLIP", theme);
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
                                .color(if clipped { theme.danger } else { theme.text_secondary }),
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
                    draw_meter(ui, state, theme, 22.0);
                });
            });
        });
}

fn draw_footer(ui: &mut egui::Ui, snapshot: &EditorSnapshot, theme: &Theme) {
    Frame::new()
        .fill(theme.base)
        .inner_margin(Margin::symmetric(2, 2))
        .show(ui, |ui| {
            ui.set_height(FOOTER_HEIGHT - 4.0);
            ui.horizontal_centered(|ui| {
                ui.label(
                    RichText::new("CLAP · VST3 · AU")
                        .monospace()
                        .size(8.0)
                        .strong()
                        .color(theme.text_secondary),
                );
                ui.label(
                    RichText::new(format!("{:.1} kHz", snapshot.sample_rate as f32 / 1000.0))
                        .monospace()
                        .size(8.0)
                        .color(theme.text_tertiary),
                );
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    ui.label(
                        RichText::new(footer_status(snapshot))
                            .monospace()
                            .size(8.0)
                            .color(status_color(snapshot, theme)),
                    );
                    ui.label(
                        RichText::new("GPL-3.0 · local only")
                            .monospace()
                            .size(8.0)
                            .color(theme.text_tertiary),
                    );
                });
            });
        });
}

fn footer_status(snapshot: &EditorSnapshot) -> String {
    if snapshot.status.systemwide_correction {
        "Double correction · warning".to_string()
    } else if snapshot.status.sample_rate_mismatch {
        "Rate mismatch · coefficients recomputed".to_string()
    } else if snapshot.status.state == ProfileRuntimeState::Error {
        "Profile error · last good kept".to_string()
    } else if snapshot.status.state == ProfileRuntimeState::Loading {
        "Loading profile…".to_string()
    } else if snapshot.status.state == ProfileRuntimeState::StoredCorrection {
        "Stored correction · local only".to_string()
    } else {
        "Correction active · local only".to_string()
    }
}

fn status_color(snapshot: &EditorSnapshot, theme: &Theme) -> Color32 {
    if snapshot.status.systemwide_correction || snapshot.status.sample_rate_mismatch {
        theme.warning
    } else if snapshot.status.state == ProfileRuntimeState::Error {
        theme.danger
    } else {
        theme.text_secondary
    }
}

fn draw_switch(ui: &mut egui::Ui, checked: bool, theme: &Theme) -> Response {
    let (rect, response) = ui.allocate_exact_size(Vec2::new(36.0, 20.0), Sense::click());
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

fn draw_meter(ui: &mut egui::Ui, state: &mut EditorState, theme: &Theme, height: f32) {
    let (rect, _) = ui.allocate_exact_size(Vec2::new(18.0, height), Sense::hover());
    let (left, right) = state.meter.peaks();
    state.meter_l = decay(state.meter_l, left);
    state.meter_r = decay(state.meter_r, right);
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

fn decay(held: f32, current: f32) -> f32 {
    if current >= held {
        current
    } else {
        held * 0.90
    }
}

fn output_knob(
    ui: &mut egui::Ui,
    state: &EditorState,
    setter: &ParamSetter,
    theme: &Theme,
    compact: bool,
) -> bool {
    let size = if compact { 46.0 } else { 54.0 };
    let (rect, response) = ui.allocate_exact_size(Vec2::splat(size), Sense::click_and_drag());
    let value = state.params.output_trim_db.value();
    let mut changed = false;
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

fn latency_label(mode: LatencyMode) -> &'static str {
    match mode {
        LatencyMode::ZeroLatency => "Zero latency",
        LatencyMode::Balanced => "Balanced",
        LatencyMode::LinearPhase => "Linear phase",
    }
}

fn param_slider(
    ui: &mut egui::Ui,
    setter: &ParamSetter,
    param: &FloatParam,
    label: &str,
    range: std::ops::RangeInclusive<f32>,
    suffix: &str,
) -> bool {
    let value = param.value();
    let mut edited = value;
    let response = ui.add(
        egui::Slider::new(&mut edited, range)
            .text(RichText::new(label).size(10.0))
            .show_value(true)
            .fixed_decimals(1)
            .suffix(suffix.to_string()),
    );
    let changed = response.changed() && (edited - value).abs() > 0.0001;
    if changed {
        setter.begin_set_parameter(param);
        setter.set_parameter(param, edited);
        setter.end_set_parameter(param);
    }
    changed
}

fn badge(ui: &mut egui::Ui, theme: &Theme, text: &str) {
    Frame::new()
        .fill(theme.sunken)
        .stroke(Stroke::new(1.0_f32, theme.border))
        .corner_radius(CornerRadius::same(5))
        .inner_margin(Margin::symmetric(7, 3))
        .show(ui, |ui| {
            ui.label(
                RichText::new(text)
                    .monospace()
                    .size(8.0)
                    .color(theme.text_secondary),
            );
        });
}

fn overline(ui: &mut egui::Ui, text: &str, theme: &Theme) {
    ui.label(
        RichText::new(text)
            .monospace()
            .size(8.0)
            .strong()
            .color(theme.text_tertiary),
    );
}

fn draw_appearance_window(ctx: &egui::Context, state: &mut EditorState) {
    let mut open = state.show_appearance;
    let theme = Theme::resolve(state.appearance);
    egui::Window::new("Appearance")
        .id(egui::Id::new("nf-appearance"))
        .open(&mut open)
        .collapsible(false)
        .resizable(false)
        .default_width(270.0)
        .show(ctx, |ui| {
            overline(ui, "ACCENT", &theme);
            ui.horizontal_wrapped(|ui| {
                for preset in AccentPreset::ALL {
                    let (rect, response) = ui.allocate_exact_size(Vec2::splat(22.0), Sense::click());
                    let color = Theme::resolve(AppearanceSettings {
                        accent: preset,
                        ..state.appearance
                    })
                    .accent;
                    ui.painter().circle_filled(rect.center(), 8.0, color);
                    if state.appearance.accent == preset {
                        ui.painter().circle_stroke(
                            rect.center(),
                            10.0,
                            Stroke::new(1.5_f32, theme.text),
                        );
                    }
                    if response.clicked() {
                        state.set_appearance(AppearanceSettings {
                            accent: preset,
                            ..state.appearance
                        });
                    }
                    response.on_hover_text(preset.label());
                }
            });
            ui.add_space(6.0);
            overline(ui, "CONTRAST", &theme);
            let mut contrast = state.appearance.contrast;
            if ui
                .add(
                    egui::Slider::new(&mut contrast, 0.0..=100.0)
                        .show_value(true)
                        .fixed_decimals(0)
                        .suffix(" / 100"),
                )
                .changed()
            {
                state.set_appearance(AppearanceSettings {
                    contrast,
                    ..state.appearance
                });
            }
            ui.add_space(6.0);
            overline(ui, "THEME", &theme);
            ui.horizontal(|ui| {
                for mode in [ThemeMode::Light, ThemeMode::Dark] {
                    if ui
                        .selectable_label(
                            state.appearance.theme == mode,
                            match mode {
                                ThemeMode::Light => "Light",
                                ThemeMode::Dark => "Dark",
                            },
                        )
                        .clicked()
                    {
                        state.set_appearance(AppearanceSettings {
                            theme: mode,
                            ..state.appearance
                        });
                    }
                }
            });
            ui.add_space(4.0);
            ui.label(
                RichText::new(
                    "Contrast interpolates text, border and surface tokens toward High Contrast Pro. Chart series stay fixed.",
                )
                .size(8.5)
                .color(theme.text_tertiary),
            );
        });
    state.show_appearance = open;
}

fn draw_systemwide_help(ctx: &egui::Context, state: &mut EditorState) {
    let mut open = state.show_systemwide_help;
    let mut close = false;
    let theme = Theme::resolve(state.appearance);
    egui::Window::new("Disable systemwide correction")
        .id(egui::Id::new("nf-systemwide-help"))
        .open(&mut open)
        .collapsible(false)
        .resizable(false)
        .default_width(360.0)
        .show(ctx, |ui| {
            ui.label(
                RichText::new(
                    "Neutrafi is reporting that systemwide correction is active as well as this plugin. You are hearing two corrections.",
                )
                .size(11.0)
                .color(theme.text),
            );
            ui.add_space(6.0);
            ui.label(
                RichText::new(
                    "Open Neutrafi → Home and turn off Systemwide correction, or switch the desktop to a profile without it. The plugin never silently bypasses itself.",
                )
                .size(10.0)
                .color(theme.text_secondary),
            );
            ui.add_space(6.0);
            ui.label(
                RichText::new(
                    "TODO(plugin-ipc): wire this action to the desktop app's local control endpoint when it exists. Until then this is instruction-only.",
                )
                .monospace()
                .size(8.5)
                .color(theme.text_tertiary),
            );
            ui.add_space(8.0);
            ui.horizontal(|ui| {
                if ui
                    .add(
                        egui::Button::new(RichText::new("Close").size(10.0))
                            .fill(theme.sunken)
                            .stroke(Stroke::new(1.0_f32, theme.border)),
                    )
                    .clicked()
                {
                    close = true;
                }
            });
        });
    if close {
        open = false;
    }
    state.show_systemwide_help = open;
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use nih_plug::context::PluginApi;
    use nih_plug::prelude::{GuiContext, ParamPtr, PluginState};

    use super::*;
    use crate::profile::{profile_worker_channel, ProfileCommandReceiver};

    struct DummyGui;

    impl GuiContext for DummyGui {
        fn plugin_api(&self) -> PluginApi {
            PluginApi::Clap
        }

        fn request_resize(&self) -> bool {
            false
        }

        unsafe fn raw_begin_set_parameter(&self, _param: ParamPtr) {}

        unsafe fn raw_set_parameter_normalized(&self, _param: ParamPtr, _normalized: f32) {}

        unsafe fn raw_end_set_parameter(&self, _param: ParamPtr) {}

        fn get_state(&self) -> PluginState {
            PluginState {
                version: String::new(),
                params: BTreeMap::new(),
                fields: BTreeMap::new(),
            }
        }

        fn set_state(&self, _state: PluginState) {}
    }

    fn test_state() -> (EditorState, ProfileCommandReceiver) {
        let params = Arc::new(PluginParams::default());
        let appearance = params.appearance();
        let appearance_target_mode = params.target_mode.value();
        let (control, commands) = profile_worker_channel();
        (
            EditorState {
                params,
                snapshot: Arc::new(Mutex::new(EditorSnapshot::default())),
                control,
                meter: Arc::new(MeterState::new()),
                egui_state: EguiState::from_size(760, 480),
                sample_rate: 48_000,
                applied_appearance: appearance,
                appearance,
                meter_l: 0.0,
                meter_r: 0.0,
                held_bypass: false,
                previous_bypass: false,
                show_appearance: false,
                show_systemwide_help: false,
                target_mode_ui: appearance_target_mode,
            },
            commands,
        )
    }

    #[test]
    fn single_panel_renders_at_default_and_minimum_sizes() {
        let dummy = DummyGui;
        let setter = ParamSetter::new(&dummy);
        for (width, height) in [(760.0, 480.0), (600.0, 360.0), (1140.0, 720.0)] {
            let (mut state, _commands) = test_state();
            let snapshot = state.snapshot.lock().expect("snapshot").clone();
            let ctx = egui::Context::default();
            let input = egui::RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(width, height))),
                ..Default::default()
            };
            let output = ctx.run(input, |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    draw_panel(ui, &mut state, &setter, &snapshot);
                });
            });
            assert!(
                !output.shapes.is_empty(),
                "editor produced no shapes at {width}x{height}"
            );
        }
    }

    #[test]
    fn appearance_changes_apply_on_the_next_frame() {
        let (mut state, _commands) = test_state();
        let ctx = egui::Context::default();
        state.apply_style(&ctx);
        assert!(!ctx.style().visuals.dark_mode);

        state.set_appearance(AppearanceSettings {
            theme: ThemeMode::Dark,
            accent: crate::theme::AccentPreset::Teal,
            contrast: 80.0,
        });
        state.apply_style_if_needed(&ctx);
        assert!(ctx.style().visuals.dark_mode);
        assert_eq!(state.appearance.accent, crate::theme::AccentPreset::Teal);
        assert_eq!(state.appearance.contrast, 80.0);
    }

    #[test]
    fn minimum_size_with_every_warning_still_renders() {
        let (mut state, _commands) = test_state();
        let mut snapshot = state.snapshot.lock().expect("snapshot").clone();
        snapshot.status.systemwide_correction = true;
        snapshot.status.sample_rate_mismatch = true;
        snapshot.status.state = ProfileRuntimeState::Error;
        snapshot.status.detail = "test error".to_string();
        let dummy = DummyGui;
        let setter = ParamSetter::new(&dummy);
        let ctx = egui::Context::default();
        let input = egui::RawInput {
            screen_rect: Some(Rect::from_min_size(
                Pos2::ZERO,
                Vec2::new(MIN_WIDTH, MIN_HEIGHT),
            )),
            ..Default::default()
        };
        let output = ctx.run(input, |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                draw_panel(ui, &mut state, &setter, &snapshot);
            });
        });
        assert!(!output.shapes.is_empty());
    }

    #[test]
    fn double_correction_warning_and_appearance_window_render() {
        let (mut state, _commands) = test_state();
        let mut snapshot = state.snapshot.lock().expect("snapshot").clone();
        snapshot.status.systemwide_correction = true;
        snapshot.status.sample_rate_mismatch = true;
        snapshot.status.detail = "test".to_string();
        state.show_appearance = true;
        state.show_systemwide_help = true;
        let dummy = DummyGui;
        let setter = ParamSetter::new(&dummy);
        let ctx = egui::Context::default();
        let input = egui::RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(760.0, 480.0))),
            ..Default::default()
        };
        let output = ctx.run(input, |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                draw_panel(ui, &mut state, &setter, &snapshot);
            });
            draw_appearance_window(ctx, &mut state);
            draw_systemwide_help(ctx, &mut state);
        });
        assert!(!output.shapes.is_empty());
    }

    #[derive(Clone)]
    struct RasterTexture {
        width: usize,
        height: usize,
        pixels: Vec<Color32>,
    }

    fn collect_textures(
        textures_delta: &egui::TexturesDelta,
        textures: &mut std::collections::HashMap<egui::TextureId, RasterTexture>,
    ) {
        for (id, delta) in &textures_delta.set {
            let (pixels, width, height) = match &delta.image {
                egui::ImageData::Font(font) => {
                    let pixels = font
                        .pixels
                        .iter()
                        .map(|coverage| {
                            let alpha = (coverage.clamp(0.0, 1.0) * 255.0).round() as u8;
                            Color32::from_rgba_unmultiplied(255, 255, 255, alpha)
                        })
                        .collect();
                    (pixels, font.size[0], font.size[1])
                }
                egui::ImageData::Color(image) => {
                    (image.pixels.clone(), image.size[0], image.size[1])
                }
            };
            if let Some(pos) = delta.pos {
                if let Some(existing) = textures.get_mut(id) {
                    for row in 0..height {
                        for column in 0..width {
                            let x = pos[0] + column;
                            let y = pos[1] + row;
                            if x < existing.width && y < existing.height {
                                existing.pixels[y * existing.width + x] =
                                    pixels[row * width + column];
                            }
                        }
                    }
                }
            } else {
                textures.insert(
                    *id,
                    RasterTexture {
                        width,
                        height,
                        pixels,
                    },
                );
            }
        }
    }

    fn rasterize(
        primitives: &[egui::ClippedPrimitive],
        textures: &std::collections::HashMap<egui::TextureId, RasterTexture>,
        width: usize,
        height: usize,
        background: Color32,
    ) -> Vec<u8> {
        let mut framebuffer = vec![background; width * height];
        let white = RasterTexture {
            width: 1,
            height: 1,
            pixels: vec![Color32::WHITE],
        };

        for clipped in primitives {
            let egui::epaint::Primitive::Mesh(mesh) = &clipped.primitive else {
                continue;
            };
            let texture = textures.get(&mesh.texture_id).unwrap_or(&white);
            let clip = clipped.clip_rect;
            let clip_min_x = (clip.min.x.round() as i32).max(0) as usize;
            let clip_min_y = (clip.min.y.round() as i32).max(0) as usize;
            let clip_max_x = (clip.max.x.round() as i32).max(0) as usize;
            let clip_max_y = (clip.max.y.round() as i32).max(0) as usize;
            let clip_max_x = clip_max_x.min(width);
            let clip_max_y = clip_max_y.min(height);

            for triangle in mesh.indices.as_chunks::<3>().0 {
                let v0 = mesh.vertices[triangle[0] as usize];
                let v1 = mesh.vertices[triangle[1] as usize];
                let v2 = mesh.vertices[triangle[2] as usize];
                let x0 = v0.pos.x;
                let y0 = v0.pos.y;
                let x1 = v1.pos.x;
                let y1 = v1.pos.y;
                let x2 = v2.pos.x;
                let y2 = v2.pos.y;
                let denominator = (y1 - y2) * (x0 - x2) + (x2 - x1) * (y0 - y2);
                if denominator.abs() < 1e-6 {
                    continue;
                }
                let min_x = x0.min(x1).min(x2).floor().max(clip_min_x as f32) as usize;
                let max_x = x0.max(x1).max(x2).ceil().min(clip_max_x as f32) as usize;
                let min_y = y0.min(y1).min(y2).floor().max(clip_min_y as f32) as usize;
                let max_y = y0.max(y1).max(y2).ceil().min(clip_max_y as f32) as usize;

                for py in min_y..max_y {
                    for px in min_x..max_x {
                        let sample_x = px as f32 + 0.5;
                        let sample_y = py as f32 + 0.5;
                        let w0 = ((y1 - y2) * (sample_x - x2) + (x2 - x1) * (sample_y - y2))
                            / denominator;
                        let w1 = ((y2 - y0) * (sample_x - x2) + (x0 - x2) * (sample_y - y2))
                            / denominator;
                        let w2 = 1.0 - w0 - w1;
                        if w0 < -0.001 || w1 < -0.001 || w2 < -0.001 {
                            continue;
                        }
                        let u = w0 * v0.uv.x + w1 * v1.uv.x + w2 * v2.uv.x;
                        let v = w0 * v0.uv.y + w1 * v1.uv.y + w2 * v2.uv.y;
                        let tex_x = ((u * texture.width as f32) as isize)
                            .clamp(0, texture.width as isize - 1)
                            as usize;
                        let tex_y = ((v * texture.height as f32) as isize)
                            .clamp(0, texture.height as isize - 1)
                            as usize;
                        let texel = texture.pixels[tex_y * texture.width + tex_x];
                        let color = interpolate_color(v0.color, v1.color, v2.color, w0, w1, w2);
                        let alpha = (u32::from(color.a()) * u32::from(texel.a()) / 255) as u8;
                        if alpha == 0 {
                            continue;
                        }
                        let source = Color32::from_rgba_unmultiplied(
                            (u32::from(color.r()) * u32::from(texel.r()) / 255) as u8,
                            (u32::from(color.g()) * u32::from(texel.g()) / 255) as u8,
                            (u32::from(color.b()) * u32::from(texel.b()) / 255) as u8,
                            alpha,
                        );
                        let destination = framebuffer[py * width + px];
                        framebuffer[py * width + px] = blend(destination, source);
                    }
                }
            }
        }

        let mut rgba = Vec::with_capacity(width * height * 4);
        for pixel in framebuffer {
            rgba.extend_from_slice(&[pixel.r(), pixel.g(), pixel.b(), 255]);
        }
        rgba
    }

    fn interpolate_color(a: Color32, b: Color32, c: Color32, wa: f32, wb: f32, wc: f32) -> Color32 {
        let channel = |x: u8, y: u8, z: u8| {
            (wa * f32::from(x) + wb * f32::from(y) + wc * f32::from(z))
                .round()
                .clamp(0.0, 255.0) as u8
        };
        Color32::from_rgba_unmultiplied(
            channel(a.r(), b.r(), c.r()),
            channel(a.g(), b.g(), c.g()),
            channel(a.b(), b.b(), c.b()),
            channel(a.a(), b.a(), c.a()),
        )
    }

    fn blend(destination: Color32, source: Color32) -> Color32 {
        let alpha = f32::from(source.a()) / 255.0;
        let channel = |dst: u8, src: u8| {
            (f32::from(src) * alpha + f32::from(dst) * (1.0 - alpha))
                .round()
                .clamp(0.0, 255.0) as u8
        };
        Color32::from_rgb(
            channel(destination.r(), source.r()),
            channel(destination.g(), source.g()),
            channel(destination.b(), source.b()),
        )
    }

    fn write_png(path: &std::path::Path, width: usize, height: usize, rgba: &[u8]) {
        let file = std::fs::File::create(path).expect("create screenshot");
        let mut encoder =
            png::Encoder::new(std::io::BufWriter::new(file), width as u32, height as u32);
        encoder.set_color(png::ColorType::Rgba);
        encoder.set_depth(png::BitDepth::Eight);
        let mut writer = encoder.write_header().expect("png header");
        writer.write_image_data(rgba).expect("png data");
    }

    fn realistic_snapshot() -> EditorSnapshot {
        let frequencies = crate::snapshot::graph_frequencies();
        let mut snapshot = EditorSnapshot::for_sample_rate(48_000);
        snapshot.status.state = ProfileRuntimeState::Loaded;
        snapshot.status.selection = ProfileSelection {
            mode: ProfileMode::Fixed,
            profile_id: Some("studio-room".to_string()),
        };
        snapshot.status.profile_id = Some("studio-room".to_string());
        snapshot.status.profile_name = Some("Studio room".to_string());
        snapshot.status.designed_sample_rate = Some(48_000);
        snapshot.target_mode = TargetMode::Preference;
        snapshot.target_label = "Preference".to_string();
        snapshot.profiles = vec![
            crate::profile::ProfileListEntry {
                id: "studio-room".to_string(),
                name: "Studio room".to_string(),
            },
            crate::profile::ProfileListEntry {
                id: "headphones".to_string(),
                name: "Open-back headphones".to_string(),
            },
        ];
        snapshot.frequencies = frequencies.clone();
        snapshot.correction_db = frequencies
            .iter()
            .map(|frequency| {
                let log = frequency.log10();
                2.4 * (-((log - 2.9) / 0.5).powi(2)).exp()
                    - 2.6 * (-((log - 1.75) / 0.35).powi(2)).exp()
                    - 1.2 * (-((log - 4.0) / 0.6).powi(2)).exp()
            })
            .collect();
        snapshot.target_db = frequencies
            .iter()
            .map(|frequency| {
                let log = frequency.log10();
                5.8 * (-((log - 2.02) / 0.28).powi(2)).exp() - 2.2 * ((log - 3.0) / 1.3).max(0.0)
            })
            .collect();
        snapshot.result_db = snapshot
            .correction_db
            .iter()
            .zip(snapshot.target_db.iter())
            .map(|(correction, target)| correction + target)
            .collect();
        snapshot.max_boost_db = snapshot.result_db.iter().copied().fold(0.0_f32, f32::max);
        snapshot
    }

    #[test]
    #[ignore = "writes a PNG artifact for visual review"]
    fn render_headless_screenshot() {
        let dummy = DummyGui;
        let setter = ParamSetter::new(&dummy);
        for (name, appearance) in [
            (
                "nf-plugin-editor-light",
                AppearanceSettings {
                    accent: crate::theme::AccentPreset::Blue,
                    contrast: 12.0,
                    theme: ThemeMode::Light,
                },
            ),
            (
                "nf-plugin-editor-dark",
                AppearanceSettings {
                    accent: crate::theme::AccentPreset::Blue,
                    contrast: 12.0,
                    theme: ThemeMode::Dark,
                },
            ),
        ] {
            let (mut state, _commands) = test_state();
            state.params.set_appearance(appearance);
            state.appearance = appearance;
            state.applied_appearance = appearance;
            state.target_mode_ui = TargetMode::Preference;
            state.snapshot = Arc::new(Mutex::new(realistic_snapshot()));
            let snapshot = state.snapshot.lock().expect("snapshot").clone();
            let ctx = egui::Context::default();
            state.apply_style(&ctx);
            let width = 760.0;
            let height = 480.0;
            let input = egui::RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(width, height))),
                ..Default::default()
            };
            let output = ctx.run(input, |ctx| {
                egui::CentralPanel::default()
                    .frame(egui::Frame::NONE)
                    .show(ctx, |ui| {
                        draw_panel(ui, &mut state, &setter, &snapshot);
                    });
            });
            let pixels_per_point = output.pixels_per_point;
            let primitives = ctx.tessellate(output.shapes, pixels_per_point);
            let mut textures = std::collections::HashMap::new();
            collect_textures(&output.textures_delta, &mut textures);
            let pixel_width = (width * pixels_per_point).round() as usize;
            let pixel_height = (height * pixels_per_point).round() as usize;
            let theme = Theme::resolve(appearance);
            let rgba = rasterize(
                &primitives,
                &textures,
                pixel_width,
                pixel_height,
                theme.base,
            );
            let path = std::env::temp_dir().join(format!("{name}.png"));
            write_png(&path, pixel_width, pixel_height, &rgba);
            assert!(path.is_file());
            eprintln!("wrote {}", path.display());
        }
    }
}
