//! Editor state and the host-facing `NiceEguiApp` glue.
#![allow(clippy::wildcard_imports)]

use super::*;

pub struct EditorState {
    pub(super) params: Arc<PluginParams>,
    pub(super) snapshot: Arc<Mutex<EditorSnapshot>>,
    pub(super) control: ProfileUpdateHandle,
    pub(super) meter: Arc<MeterState>,
    /// Set by `NiceEguiApp::build` while an editor window is open.
    pub(super) gui_context: Option<GuiContext>,
    /// True until the first frame of each editor open has compared the saved
    /// window size with the current baseview window.
    pub(super) restore_size_pending: bool,
    pub(super) sample_rate: u32,
    pub(super) applied_appearance: AppearanceSettings,
    pub(super) appearance: AppearanceSettings,
    pub(super) meter_l: f32,
    pub(super) meter_r: f32,
    pub(super) held_bypass: bool,
    pub(super) previous_bypass: bool,
    pub(super) bypass_hold: HoldBypass,
    /// The bypass value to go back to if the window closes now, while a hold is
    /// open. Shared with the guard that the window owns.
    pub(super) open_hold: Arc<Mutex<Option<bool>>>,
    /// Whether the profile picker was open on the last frame.
    pub(super) picker_open: bool,
    pub(super) show_appearance: bool,
    pub(super) show_systemwide_help: bool,
    /// Last target mode drawn by the editor. Kept in the UI state so the
    /// picker updates on the same frame as the click instead of waiting for
    /// the worker snapshot. It is resynced from the host parameter every frame
    /// so host automation of `target` moves the picker.
    pub(super) target_mode_ui: TargetMode,
    /// Local control endpoint to the desktop app. The background thread does
    /// all socket I/O; this field only carries the latest status and command
    /// channel to the GUI thread.
    pub(super) ipc: IpcClient,
    /// Failure of the last user action (profile choice, file load), as
    /// (title, body). Shared with the file-dialog thread, which cannot reach
    /// this struct. Cleared when the next action starts.
    pub(super) action_notice: Arc<Mutex<Option<(&'static str, String)>>>,
}

impl NiceEguiApp for EditorState {
    fn build(
        &mut self,
        egui_ctx: egui::Context,
        nice_gui_ctx: GuiContext,
        _frame: &mut nice_plug_egui::Frame,
    ) -> Result<(), nice_plug_egui::baseview::HandlerError> {
        install_fonts(&egui_ctx);
        self.apply_style(&egui_ctx);
        open_hold_control(self, &egui_ctx, nice_gui_ctx.clone());
        self.gui_context = Some(nice_gui_ctx);
        self.ipc.start();
        self.restore_size_pending = true;
        Ok(())
    }

    fn ui(&mut self, ui: &mut egui::Ui, frame: &mut nice_plug_egui::Frame) {
        let ctx = ui.ctx().clone();
        let window_size = frame.baseview_window().size();
        let current_size =
            rounded_logical_size(window_size.logical.width, window_size.logical.height);
        if let Some(size) = self.take_initial_resize(current_size) {
            // Queue the resize for egui-baseview: it resizes the baseview
            // window (which calls `resized` and notifies the nice-plug host
            // resize callback) after this frame returns. Resizing from `build`
            // would re-enter `resized` while the app lock is held.
            ctx.send_viewport_cmd(egui::ViewportCommand::InnerSize(size));
        }
        self.apply_style_if_needed(&ctx);
        let snapshot = match self.snapshot.lock() {
            Ok(guard) => guard.clone(),
            Err(poisoned) => poisoned.into_inner().clone(),
        };
        self.sample_rate = snapshot.sample_rate;
        let Some(gui_context) = self.gui_context.clone() else {
            return;
        };
        let setter = gui_context.param_setter();
        ResizableWindow::new("nf-plugin-editor")
            .min_size(Vec2::new(MIN_WIDTH, MIN_HEIGHT))
            .show(ui, |ui| {
                draw_panel(ui, self, &setter, &snapshot);
            });

        if self.show_appearance {
            draw_appearance_window(&ctx, self);
        }
        if self.show_systemwide_help {
            draw_systemwide_help(&ctx, self);
        }
    }

    fn resized(&mut self, new_size: nice_plug_egui::baseview::WindowSize) {
        let size = rounded_logical_size(new_size.logical.width, new_size.logical.height);
        self.record_resize(size);
    }

    fn editor_closed(&mut self) {
        self.gui_context = None;
        self.restore_size_pending = false;
    }
}

pub(super) fn rounded_logical_size(width: f64, height: f64) -> (u32, u32) {
    (
        width.round().clamp(0.0, u32::MAX as f64) as u32,
        height.round().clamp(0.0, u32::MAX as f64) as u32,
    )
}

pub(super) fn restored_window_size(saved: (u32, u32), current: (u32, u32)) -> Option<Vec2> {
    (saved != current).then(|| Vec2::new(saved.0 as f32, saved.1 as f32))
}

impl EditorState {
    /// Return a viewport size command once per editor open when the saved
    /// editor size differs from the window baseview opened with.
    /// Saves a new window size, except before the saved size is restored: the
    /// window reports its opening size (macOS also on its first scale update)
    /// before the first frame, and that must not replace the saved size.
    pub(super) fn record_resize(&mut self, size: (u32, u32)) {
        if !self.restore_size_pending {
            self.params.editor_state.set_size(size);
        }
    }

    pub(super) fn take_initial_resize(&mut self, current_size: (u32, u32)) -> Option<Vec2> {
        if !self.restore_size_pending {
            return None;
        }
        self.restore_size_pending = false;
        restored_window_size(self.params.editor_state.size(), current_size)
    }

    pub(super) fn apply_style_if_needed(&mut self, ctx: &egui::Context) {
        let appearance = self.params.appearance();
        self.appearance = appearance;
        if appearance != self.applied_appearance {
            self.applied_appearance = appearance;
            self.apply_style(ctx);
        }
    }

    pub(super) fn apply_style(&self, ctx: &egui::Context) {
        let theme = Theme::resolve(self.appearance);
        let mut style = (*ctx.style_of(egui::Theme::Dark)).clone();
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
        // Liquid Glass: capsule controls on opaque glass (egui has no blur).
        let capsule = CornerRadius::same(255);
        visuals.panel_fill = theme.base;
        visuals.window_fill = theme.overlay;
        visuals.extreme_bg_color = theme.sunken;
        visuals.faint_bg_color = theme.raised;
        visuals.override_text_color = Some(theme.text);
        visuals.hyperlink_color = theme.accent;
        visuals.window_stroke = Stroke::new(1.0_f32, theme.border);
        visuals.window_corner_radius = CornerRadius::same(16);
        visuals.menu_corner_radius = CornerRadius::same(12);
        visuals.window_shadow = egui::Shadow {
            offset: [0, 10],
            blur: 28,
            spread: 0,
            color: theme.shadow,
        };
        visuals.popup_shadow = egui::Shadow {
            offset: [0, 6],
            blur: 16,
            spread: 0,
            color: theme.shadow,
        };
        visuals.slider_trailing_fill = true;
        visuals.widgets.noninteractive.bg_fill = theme.raised;
        visuals.widgets.noninteractive.weak_bg_fill = theme.raised;
        visuals.widgets.noninteractive.bg_stroke = Stroke::new(1.0_f32, theme.border_subtle);
        visuals.widgets.noninteractive.fg_stroke = Stroke::new(1.0_f32, theme.text_secondary);
        visuals.widgets.noninteractive.corner_radius = CornerRadius::same(10);
        // `bg_fill` is the slider rail and handle; `weak_bg_fill` is the
        // button, combo and drag-value capsule.
        visuals.widgets.inactive.bg_fill = theme.sunken;
        visuals.widgets.inactive.weak_bg_fill = theme.control;
        visuals.widgets.inactive.bg_stroke = Stroke::new(1.0_f32, theme.border);
        visuals.widgets.inactive.fg_stroke = Stroke::new(1.5_f32, theme.text);
        visuals.widgets.inactive.corner_radius = capsule;
        visuals.widgets.hovered.bg_fill = theme.control_hover;
        visuals.widgets.hovered.weak_bg_fill = theme.control_hover;
        visuals.widgets.hovered.bg_stroke = Stroke::new(1.0_f32, theme.border_strong);
        visuals.widgets.hovered.fg_stroke = Stroke::new(1.5_f32, theme.text);
        visuals.widgets.hovered.corner_radius = capsule;
        // Pressed and keyboard-focused widgets: accent-lit rim (focus ring).
        visuals.widgets.active.bg_fill = theme.accent;
        visuals.widgets.active.weak_bg_fill = theme.accent_subtle;
        visuals.widgets.active.bg_stroke = Stroke::new(1.5_f32, theme.accent_focus);
        visuals.widgets.active.fg_stroke = Stroke::new(1.5_f32, theme.text);
        visuals.widgets.active.corner_radius = capsule;
        visuals.widgets.open.bg_fill = theme.control_hover;
        visuals.widgets.open.weak_bg_fill = theme.control_hover;
        visuals.widgets.open.bg_stroke = Stroke::new(1.0_f32, theme.accent_focus);
        visuals.widgets.open.fg_stroke = Stroke::new(1.5_f32, theme.text);
        visuals.widgets.open.corner_radius = capsule;
        visuals.selection.bg_fill = theme.accent_subtle;
        visuals.selection.stroke = Stroke::new(1.0_f32, theme.accent_focus);
        style.visuals = visuals;
        ctx.set_theme(match theme.mode {
            ThemeMode::Light => egui::ThemePreference::Light,
            ThemeMode::Dark => egui::ThemePreference::Dark,
        });
        ctx.set_style_of(egui::Theme::Dark, style.clone());
        ctx.set_style_of(egui::Theme::Light, style);
    }

    pub(super) fn set_appearance(&mut self, appearance: AppearanceSettings) {
        self.params.set_appearance(appearance);
        self.appearance = appearance.clamped();
        // Leave `applied_appearance` stale so `apply_style_if_needed()` applies
        // the new tokens on the next frame.
    }

    pub(super) fn reload_worker(&self) {
        if !self.control.reload() {
            // The worker is not running yet (or has stopped). `activate()`
            // builds the request from the current params, so this is not fatal.
            nice_plug::nice_warn!(
                "Neutrafi Monitor Correction: profile worker is not running; \
                 the change will apply when the host starts the plugin"
            );
        }
    }

    /// Open the system's file dialog. macOS wants it created on this thread, but
    /// nothing may wait here: the host keeps sending frames while the dialog is
    /// open, and baseview panics when a frame arrives inside another one.
    pub(super) fn load_file_dialog(&self) {
        #[cfg(windows)]
        if !keep_library_loaded() {
            nice_plug::nice_warn!(
                "Neutrafi Monitor Correction: Windows did not keep the plug-in \
                 loaded; close the file dialog before you remove the plug-in"
            );
        }
        let dialog = rfd::AsyncFileDialog::new()
            .add_filter("Correction JSON", &["json"])
            .set_title("Load correction file")
            .pick_file();
        let control = self.control.clone();
        let notice = Arc::clone(&self.action_notice);
        std::thread::spawn(move || {
            let Some(file) = pollster::block_on(dialog) else {
                return;
            };
            let loaded = control.load_file(file.path().to_path_buf());
            if !loaded {
                nice_plug::nice_warn!(
                    "Neutrafi Monitor Correction: profile worker is not running; \
                     the correction file was not loaded"
                );
            }
            let next = (!loaded).then(|| {
                (
                    "Correction file not loaded",
                    "The profile worker is not running, so the file was not loaded.".to_string(),
                )
            });
            *notice
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner()) = next;
        });
    }

    fn set_action_notice(&self, notice: Option<(&'static str, String)>) {
        *self
            .action_notice
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner()) = notice;
    }

    pub(super) fn apply_profile_choice(&mut self, choice: ProfileChoice) {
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
            nice_plug::nice_error!(
                "Neutrafi Monitor Correction: could not store the profile selection: {error}"
            );
            self.set_action_notice(Some((
                "Profile not changed",
                format!("Could not store the profile choice: {error}"),
            )));
            return;
        }
        self.set_action_notice(None);
        self.reload_worker();
    }
}

/// Keeps this library in the host until the host ends. `rfd` cannot close an open
/// dialog, and its threads go on in this code after the last instance is gone:
/// Windows would unload it under them and crash the host. Linux and macOS keep a
/// library whose threads still run.
#[cfg(windows)]
pub(super) fn keep_library_loaded() -> bool {
    use windows_sys::Win32::System::LibraryLoader::{
        GetModuleHandleExW, GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS, GET_MODULE_HANDLE_EX_FLAG_PIN,
    };
    let mut module = std::ptr::null_mut();
    // SAFETY: with FROM_ADDRESS the name is any address inside the library, and
    // `module` is valid for the write.
    let kept = unsafe {
        GetModuleHandleExW(
            GET_MODULE_HANDLE_EX_FLAG_PIN | GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS,
            keep_library_loaded as *const u16,
            &mut module,
        )
    };
    kept != 0
}
