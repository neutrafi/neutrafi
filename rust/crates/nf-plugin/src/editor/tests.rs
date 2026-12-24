#![allow(clippy::wildcard_imports)]

use std::collections::BTreeMap;

use nice_plug::context::PluginApi;
use nice_plug::prelude::{GuiContextInner, ParamPtr, PluginState};

use super::state::rounded_logical_size;
use super::*;
use crate::ipc::{IpcSnapshot, IpcStatus};
use crate::profile::{profile_worker_channel, ProfileCommandReceiver};

pub(super) struct DummyGui;

impl GuiContextInner for DummyGui {
    fn plugin_api(&self) -> PluginApi {
        PluginApi::Clap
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

    fn request_restart(&self) {}
}

/// One edit the editor sent to the host.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum HostEdit {
    Begin,
    Set(f32),
    End,
}

/// Records what the editor sends to the host. It does not change any value.
#[derive(Clone, Default)]
pub(super) struct RecordingGui(Arc<Mutex<Vec<HostEdit>>>);

impl RecordingGui {
    pub(super) fn edits(&self) -> Vec<HostEdit> {
        self.0.lock().expect("edits").clone()
    }

    fn push(&self, edit: HostEdit) {
        self.0.lock().expect("edits").push(edit);
    }
}

impl GuiContextInner for RecordingGui {
    fn plugin_api(&self) -> PluginApi {
        PluginApi::Clap
    }

    unsafe fn raw_begin_set_parameter(&self, _param: ParamPtr) {
        self.push(HostEdit::Begin);
    }

    unsafe fn raw_set_parameter_normalized(&self, _param: ParamPtr, normalized: f32) {
        self.push(HostEdit::Set(normalized));
    }

    unsafe fn raw_end_set_parameter(&self, _param: ParamPtr) {
        self.push(HostEdit::End);
    }

    fn get_state(&self) -> PluginState {
        DummyGui.get_state()
    }

    fn set_state(&self, _state: PluginState) {}

    fn request_restart(&self) {}
}

pub(super) fn test_state() -> (EditorState, ProfileCommandReceiver) {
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
            gui_context: None,
            restore_size_pending: false,
            sample_rate: 48_000,
            applied_appearance: appearance,
            appearance,
            meter_l: 0.0,
            meter_r: 0.0,
            held_bypass: false,
            previous_bypass: false,
            bypass_hold: HoldBypass::default(),
            open_hold: Arc::default(),
            picker_open: false,
            show_appearance: false,
            show_systemwide_help: false,
            target_mode_ui: appearance_target_mode,
            ipc: IpcClient::disabled(),
            action_notice: Arc::new(Mutex::new(None)),
        },
        commands,
    )
}

#[test]
fn editor_fonts_cover_drawn_symbols_with_builtin_fallbacks() {
    let fonts = font_definitions();
    let proportional = fonts
        .families
        .get(&FontFamily::Proportional)
        .expect("proportional family");
    let monospace = fonts
        .families
        .get(&FontFamily::Monospace)
        .expect("monospace family");
    assert_eq!(
        proportional.first().map(String::as_str),
        Some("Inter Regular")
    );
    assert_eq!(
        monospace.first().map(String::as_str),
        Some("JetBrains Mono Regular")
    );
    assert!(proportional.iter().any(|name| name == "Ubuntu-Light"));
    assert!(monospace.iter().any(|name| name == "Hack"));

    let ctx = egui::Context::default();
    ctx.set_fonts(fonts);
    let symbols = "\u{2192}\u{00B7}\u{2212}\u{2026}\u{00B1}\u{00D7}\u{2713}";
    let output = ctx.run_pass(egui::RawInput::default(), |ctx| {
        ctx.fonts_mut(|fonts| {
            for family in [FontFamily::Proportional, FontFamily::Monospace] {
                let font_id = FontId::new(12.0, family.clone());
                assert!(
                    fonts.has_glyphs(&font_id, symbols),
                    "missing glyph in {family:?}"
                );
            }
        });
    });
    output.drop_without_applying_deltas();
}

#[test]
fn editor_restores_saved_size_only_once_when_it_differs() {
    let (mut state, _commands) = test_state();
    state.params.editor_state.set_size((900, 600));
    state.restore_size_pending = true;
    // The opening size reported before the first frame keeps the saved size.
    state.record_resize((760, 480));
    assert_eq!(state.params.editor_state.size(), (900, 600));

    assert_eq!(rounded_logical_size(899.6, 600.4), (900, 600));
    assert_eq!(
        state.take_initial_resize((760, 480)),
        Some(Vec2::new(900.0, 600.0))
    );
    assert_eq!(state.take_initial_resize((760, 480)), None);
    // After the restore, resizes are saved again.
    state.record_resize((900, 600));
    state.record_resize((820, 540));
    assert_eq!(state.params.editor_state.size(), (820, 540));
    state.params.editor_state.set_size((900, 600));

    state.restore_size_pending = true;
    assert_eq!(state.take_initial_resize((900, 600)), None);
    assert_eq!(state.take_initial_resize((760, 480)), None);
}

#[test]
fn single_panel_renders_at_default_and_minimum_sizes() {
    let dummy = DummyGui;
    let setter = ParamSetter::new(&dummy);
    for (width, height) in [(760.0, 480.0), (600.0, 360.0), (1200.0, 720.0)] {
        for mode in [
            TargetMode::Profile,
            TargetMode::Preference,
            TargetMode::Flat,
            TargetMode::Custom,
        ] {
            let (mut state, _commands) = test_state();
            Arc::get_mut(&mut state.params)
                .expect("unique params")
                .target_mode = EnumParam::new("Target", mode);
            let snapshot = state.snapshot.lock().expect("snapshot").clone();
            let ctx = egui::Context::default();
            ctx.data_mut(|data| data.insert_temp(egui::Id::unique("check-control-bounds"), true));
            let input = egui::RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(width, height))),
                ..Default::default()
            };
            let output = ctx.run_ui(input, |ui| {
                egui::CentralPanel::default().show(ui, |ui| {
                    draw_panel(ui, &mut state, &setter, &snapshot);
                });
            });
            assert!(
                !output.shapes.is_empty(),
                "editor produced no shapes at {width}x{height}"
            );
            output.drop_without_applying_deltas();
        }
    }
}

#[test]
fn footer_shows_bypassed_in_amber_while_bypass_is_active() {
    let mut snapshot = EditorSnapshot::default();
    snapshot.status.state = ProfileRuntimeState::Loaded;
    let theme = Theme::resolve(AppearanceSettings::default());

    let (text, tone) = footer_status(&snapshot, "Den", false, true, true);
    assert_eq!(text, "Bypassed · Original sound");
    assert_eq!(tone, FooterTone::Warning);
    assert_eq!(status_color(tone, &theme), theme.warning);
    assert_eq!(status_dot_color(tone, &theme), theme.warning);

    let (text, tone) = footer_status(&snapshot, "Den", false, true, false);
    assert_eq!(text, "On · Nothing to change");
    assert_eq!(tone, FooterTone::Active);
    assert_eq!(status_dot_color(tone, &theme), theme.live);
}

#[test]
fn latency_text_shows_the_active_bank_latency() {
    assert_eq!(latency_text(0, 48_000), "0.0 ms · 48.0 k");
    assert_eq!(
        latency_text(
            nf_correction::FRACTIONAL_DELAY_LATENCY_SAMPLES as u32,
            48_000
        ),
        "0.5 ms · 48.0 k"
    );
}

#[test]
fn stored_correction_header_shows_the_loaded_file_name() {
    let (state, _commands) = test_state();
    let mut snapshot = EditorSnapshot::default();
    assert_eq!(
        current_profile_label(&state, &snapshot),
        "Stored correction"
    );

    state
        .params
        .set_loaded_correction(r#"{"enabled":true}"#, "studio-fix.json");
    assert_eq!(current_profile_label(&state, &snapshot), "studio-fix.json");

    snapshot.status.selection.mode = ProfileMode::FollowActiveDesktop;
    snapshot.status.profile_name = Some("Desktop active".to_string());
    assert_eq!(current_profile_label(&state, &snapshot), "Desktop active");
}

#[test]
fn target_picker_resyncs_from_host_automation() {
    let (mut state, _commands) = test_state();
    // The host parameter is Profile; the visible picker still shows a
    // stale value from before the host automation would have arrived.
    state.target_mode_ui = TargetMode::Custom;
    sync_target_mode(&mut state);
    assert_eq!(state.target_mode_ui, TargetMode::Profile);
    // The picker column reads the synced value, so a host change is
    // visible on the next frame without reopening the editor.
    let dummy = DummyGui;
    let setter = ParamSetter::new(&dummy);
    let theme = Theme::resolve(state.appearance);
    let ctx = egui::Context::default();
    let input = egui::RawInput {
        screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(760.0, 480.0))),
        ..Default::default()
    };
    let output = ctx.run_ui(input, |ui| {
        egui::CentralPanel::default().show(ui, |ui| {
            draw_target_column(ui, &mut state, &setter, &EditorSnapshot::default(), &theme);
        });
    });
    output.drop_without_applying_deltas();
    assert_eq!(state.target_mode_ui, TargetMode::Profile);
}

#[test]
fn systemwide_warning_prefers_connected_ipc_status() {
    let (mut state, _commands) = test_state();
    let mut snapshot = EditorSnapshot::default();
    snapshot.status.systemwide_correction = true;

    // Not connected: the conservative file-polling flag is used.
    assert!(systemwide_active(&state, &snapshot));

    state.ipc = IpcClient::for_test(IpcSnapshot {
        connected: true,
        status: Some(IpcStatus {
            systemwide_correction_active: false,
            active_profile_id: Some("studio-room".to_string()),
        }),
        last_error: None,
        disable_error: None,
    });
    // Connected and authoritative: the stale file flag is ignored.
    assert!(!systemwide_active(&state, &snapshot));

    state.ipc = IpcClient::for_test(IpcSnapshot {
        connected: true,
        status: Some(IpcStatus {
            systemwide_correction_active: true,
            active_profile_id: Some("studio-room".to_string()),
        }),
        last_error: None,
        disable_error: None,
    });
    assert!(systemwide_active(&state, &snapshot));
}

#[test]
fn tolerance_band_is_one_bounded_strip_without_long_triangles() {
    let frequencies = vec![20.0, 100.0, 1_000.0, 10_000.0, 20_000.0];
    let target = vec![0.0, 4.0, -3.0, -6.0, -6.0];
    let plot = Rect::from_min_max(Pos2::new(0.0, 0.0), Pos2::new(200.0, 100.0));
    let scale = GraphScale { plot, y_max: 12.0 };
    let color = Color32::from_rgba_unmultiplied(1, 2, 3, 20);
    let mesh = tolerance_band_mesh(&frequencies, &target, &scale, color);

    assert_eq!(mesh.vertices.len(), frequencies.len() * 2);
    assert_eq!(mesh.indices.len(), (frequencies.len() - 1) * 6);
    for (index, target_db) in target.iter().enumerate() {
        let high = mesh.vertices[index * 2].pos;
        let low = mesh.vertices[index * 2 + 1].pos;
        assert!((high.x - low.x).abs() < 0.001);
        assert!((high.y - scale.y(target_db + TARGET_BAND_DB)).abs() < 0.001);
        assert!((low.y - scale.y(target_db - TARGET_BAND_DB)).abs() < 0.001);
        // Exactly one band: 2.4 dB tall, not a multi-octave fill.
        let dy = (low.y - high.y).abs();
        let expected = scale.y(target_db - TARGET_BAND_DB) - scale.y(target_db + TARGET_BAND_DB);
        assert!((dy - expected).abs() < 0.001);
    }
    // Each triangle only connects adjacent samples. The old convex-polygon
    // path created long triangles across the whole graph.
    for triangle in mesh.indices.chunks(3) {
        let min = triangle.iter().min().copied().unwrap();
        let max = triangle.iter().max().copied().unwrap();
        assert!(
            max - min <= 3,
            "band triangle spans non-adjacent samples: {triangle:?}"
        );
    }
}

#[test]
fn control_columns_fill_the_available_panel_width() {
    for (available, compact) in [(552.0_f32, true), (712.0, false), (1100.0, false)] {
        let columns = control_columns(available, compact);
        let total = columns.target + columns.monitor + columns.output + columns.gap * 2.0;
        assert!(
            (total - available).abs() < 0.01,
            "{available}px panel left {}px unused",
            available - total
        );
        assert!(columns.target >= 120.0);
        assert!(columns.monitor >= 110.0);
        assert!(columns.output >= 140.0);
    }
}

#[test]
fn appearance_changes_apply_on_the_next_frame() {
    let (mut state, _commands) = test_state();
    let ctx = egui::Context::default();
    state.apply_style(&ctx);
    // Plugins open dark by default.
    assert!(ctx.style_of(egui::Theme::Dark).visuals.dark_mode);

    state.set_appearance(AppearanceSettings {
        theme: ThemeMode::Light,
        accent: crate::theme::AccentPreset::Teal,
        contrast: 80.0,
    });
    state.apply_style_if_needed(&ctx);
    assert!(!ctx.style_of(egui::Theme::Dark).visuals.dark_mode);
    assert_eq!(state.appearance.accent, crate::theme::AccentPreset::Teal);
    assert_eq!(state.appearance.contrast, 80.0);
}

#[test]
fn minimum_size_with_every_warning_still_renders() {
    let (mut state, _commands) = test_state();
    let mut snapshot = state.snapshot.lock().expect("snapshot").clone();
    snapshot.status.systemwide_correction = true;
    snapshot.status.sample_rate_mismatch = true;
    snapshot.result_db.fill(-1.0);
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
    let output = ctx.run_ui(input, |ui| {
        egui::CentralPanel::default().show(ui, |ui| {
            draw_panel(ui, &mut state, &setter, &snapshot);
        });
    });
    assert!(!output.shapes.is_empty());
    output.drop_without_applying_deltas();
}

#[test]
fn double_correction_warning_and_appearance_window_render() {
    let (mut state, _commands) = test_state();
    let mut snapshot = state.snapshot.lock().expect("snapshot").clone();
    snapshot.status.systemwide_correction = true;
    snapshot.status.sample_rate_mismatch = true;
    snapshot.result_db.fill(-1.0);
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
    let output = ctx.run_ui(input, |ui| {
        let ctx = ui.ctx().clone();
        egui::CentralPanel::default().show(ui, |ui| {
            draw_panel(ui, &mut state, &setter, &snapshot);
        });
        draw_appearance_window(&ctx, &mut state);
        draw_systemwide_help(&ctx, &mut state);
    });
    assert!(!output.shapes.is_empty());
    output.drop_without_applying_deltas();
}

#[derive(Clone)]
pub(super) struct RasterTexture {
    pub(super) width: usize,
    pub(super) height: usize,
    pub(super) pixels: Vec<Color32>,
}

mod appearance;
mod bypass;
mod controls;
mod draw;
mod footer;
mod gestures;
mod graph;
mod lifecycle;
mod panel;
mod state;
mod widgets;
