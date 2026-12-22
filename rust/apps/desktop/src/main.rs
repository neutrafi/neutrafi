#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use neutrafi_desktop::capture_store;
mod app_icons;
mod bit_perfect;
mod check_commands;
mod cli;
mod config;
mod control_actions;
mod control_ipc;
mod correction_commands;
mod crash;
mod device_commands;
mod diagnostics_commands;
mod dropout_counters;
mod eq_library_commands;
mod eq_online;
mod glass;
mod host_commands;
mod issue_link;
mod launch_at_login;
#[cfg(target_os = "linux")]
mod linux_audio;
#[cfg(test)]
mod live_chain_tests;
mod local_ipc;
mod logging;
mod measure_commands;
mod media_keys;
mod name_match;
mod osd;
mod output_fallback;
mod plugin_ipc;
mod profile_store;
mod redact;
mod remote_commands;
mod report_bundle;
mod room_commands;
mod shortcuts;
#[cfg(target_os = "windows")]
mod snap_picker;
#[cfg(test)]
mod test_alloc;
mod tray;
mod ui_errors;
mod volume_control;
mod window_chrome;
#[cfg(target_os = "windows")]
mod window_edge;
#[cfg(any(target_os = "windows", test))]
#[cfg_attr(not(target_os = "windows"), allow(dead_code))]
mod windows_audio;
mod wired_tracking;

use correction_commands::CorrectionControl;
use nf_apo::{export, parse};
use nf_eq::{response_frequencies, EqEngine, GlobalEq, GRAPHIC_BAND_COUNT};
use nf_headphone::ImportError;
use nf_profile::{HeadphoneCorrection, Profile};
use nf_target::{TargetParams, TargetShape};
use profile_store::{ProfileList, ProfileStore, StoreError};
use serde::Serialize;
use std::sync::{Arc, Mutex};
use tauri::{AppHandle, Emitter, Manager, State};

const SAMPLE_RATE: u32 = 48_000;
const RESPONSE_POINTS: usize = 192;

mod app_state;
pub(crate) use app_state::AppState;

mod response_types;
pub(crate) use response_types::{AudioStatus, ResponsePoint, UiState};

mod command_error;
#[cfg(target_os = "macos")]
pub(crate) use app_state::LiveEqProcessor;
pub(crate) use command_error::CommandError;
#[cfg(target_os = "macos")]
pub(crate) use command_error::CORRECTION_FAULT_NOTICE;
mod eq_commands;
pub(crate) use eq_commands::{
    apply_apo, eq_audition, eq_load, eq_set_entry, export_apo, get_state, offload, reset,
    set_settings,
};

mod audio_commands;
mod audio_start;
#[cfg(any(target_os = "linux", target_os = "windows"))]
pub(crate) use audio_commands::stop_on_exit;
pub(crate) use audio_commands::{
    audio_status, audio_status_for, live_tap_running, restart_audio, start_audio, stop_audio,
};

mod profile_commands;
pub(crate) use profile_commands::{
    activate_profile, headphone_import_text, profile_activate, profile_create, profile_delete,
    profile_export, profile_get, profile_import, profile_list, profile_save, target_sample,
};

mod capture_commands;
pub(crate) use capture_commands::{
    capture_release_handles, capture_restore_survey, capture_storage_clear, capture_storage_usage,
};

fn main() {
    // Measurement needs its platform backend before the app or a CLI command can measure.
    #[cfg(target_os = "macos")]
    nf_measure::install_platform(&nf_audio_macos::PLATFORM);
    #[cfg(target_os = "linux")]
    nf_measure::install_platform(&nf_audio_linux::measurement::PLATFORM);
    #[cfg(target_os = "windows")]
    nf_measure::install_platform(&nf_audio_windows::measurement::PLATFORM);
    let args = cli::filter_platform_args(std::env::args_os().collect());
    if cli::is_gui_invocation(&args) {
        // Only the app writes the log file; CLI commands report to the terminal.
        logging::start();
        run_gui(cli::wants_hidden(&args));
        logging::shutdown();
        return;
    }
    cli::attach_console();
    match cli::try_parse_from(args) {
        Ok(cli) => std::process::exit(cli.run()),
        Err(error) => {
            let code = error.exit_code();
            let _ = error.print();
            std::process::exit(code);
        }
    }
}

/// ⌘Q and Quit in the app menu, the Dock or another app ask first while a
/// survey runs, as Quit in the menu bar does. A logout or shutdown never waits.
#[cfg(target_os = "macos")]
fn ask_before_quit(app: &AppHandle) {
    static APP: std::sync::OnceLock<AppHandle> = std::sync::OnceLock::new();
    extern "C" {
        fn nf_ask_before_quit(may_quit: extern "C" fn() -> bool) -> bool;
    }
    extern "C" fn may_quit() -> bool {
        let app = APP.get().filter(|_| tray::survey_running());
        if let Some(app) = app {
            tray::request_quit(app);
        }
        app.is_none()
    }
    let _ = APP.set(app.clone());
    // SAFETY: called on the main thread during setup, after tao set its app delegate. The shim
    // keeps `may_quit`, a plain function that lives as long as the program.
    if !unsafe { nf_ask_before_quit(may_quit) } {
        tracing::warn!("Neutrafi cannot ask before macOS quits it during a survey");
    }
}

fn run_gui(hidden: bool) {
    let running = || {
        if hidden {
            control_ipc::probe_running()
        } else {
            control_ipc::try_show_running()
        }
    };
    if running() {
        return;
    }
    #[cfg(target_os = "linux")]
    let _claim = match control_ipc::claim_start(running) {
        Ok(None) => return,
        Ok(claim) => claim,
        Err(error) => {
            tracing::warn!("could not claim the start: {error}");
            None
        }
    };
    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .plugin(
            tauri_plugin_autostart::Builder::new()
                .arg("--hidden")
                .build(),
        )
        .setup(move |app| {
            // Before anything else touches audio: undo a takeover a crash left behind.
            #[cfg(target_os = "linux")]
            linux_audio::recover_after_crash(app.handle());
            #[cfg(target_os = "macos")]
            ask_before_quit(app.handle());
            let config = config::install(app.handle());
            app.manage(config);
            dropout_counters::start();
            if let Some(main) = app.get_webview_window("main") {
                glass::apply(&main, glass::Glass::Main);
            }
            // Before the hidden window is shown for the first time: the [window]
            // preferences decide decorations on Windows and Linux and the button layout.
            window_chrome::install(app.handle());
            let data_dir = app.path().app_data_dir()?;
            let captures = capture_store::CaptureStore::with_root(&data_dir);
            if let Err(error) = captures.retain_recent(std::time::SystemTime::now()) {
                tracing::warn!("Could not clean up old survey recordings: {error}");
            }
            match captures.import_legacy_phone_irs() {
                Ok(report) => {
                    if !report.imported.is_empty() {
                        tracing::info!(
                            "Imported {} earlier phone recording(s).",
                            report.imported.len()
                        );
                    }
                    for failure in &report.failures {
                        tracing::warn!(
                            "Skipped earlier phone recording {}/{}: {}",
                            failure.survey_id,
                            failure.point_id,
                            failure.reason
                        );
                    }
                }
                Err(error) => tracing::warn!("Could not import earlier phone recordings: {error}"),
            }
            launch_at_login::install(app.handle());
            app.manage(AppState {
                captures: Arc::new(captures),
                ..Default::default()
            });
            let store = ProfileStore::new(data_dir.join("profiles"));
            store.ensure_seeded()?;
            app.manage(store.clone());
            // Before anything can play or read the sound.
            if let Ok(mut control) = app.state::<AppState>().correction.lock() {
                control.restore(
                    correction_commands::SoundStore::new(data_dir.join("sound.json")),
                    store.clone(),
                    correction_commands::default_output().as_deref(),
                    || correction_commands::OldSound {
                        corrections: device_commands::old_corrections(app.handle()),
                    },
                );
            }
            device_commands::restore_software_volume(app.handle(), &app.state::<AppState>());
            bit_perfect::sync(app.handle());
            remote_commands::start_on_launch(app.handle());
            app.manage(wired_tracking::WiredTracking::default());
            app.manage(eq_library_commands::EqLibraryStore::new(
                app.path().app_data_dir()?.join("eq-library"),
            ));

            let control_handler =
                Arc::new(control_actions::DesktopControl::new(app.handle().clone()));
            match control_ipc::ControlIpcServer::start(
                app.path().app_data_dir()?.as_path(),
                control_handler,
            ) {
                Ok(server) => {
                    app.manage(server);
                }
                Err(error) if error.kind() == std::io::ErrorKind::AddrInUse => {
                    // Another copy claimed the control endpoint in a
                    // simultaneous start. Ask it to show its window (unless
                    // this was a hidden tray start) and leave.
                    let handle = app.handle().clone();
                    std::thread::spawn(move || {
                        if !hidden {
                            let _ =
                                control_ipc::show_running_wait(std::time::Duration::from_secs(10));
                        }
                        handle.exit(0);
                    });
                    return Ok(());
                }
                Err(error) => {
                    tracing::error!("Neutrafi control IPC endpoint is unavailable: {error}");
                }
            }

            // Local-only plugin control endpoint. A failure (for example a
            // platform without a Unix socket) must not stop the audio app; the
            // plugin keeps its instruction-only fallback in that case.
            let correction = {
                let state = app.state::<AppState>();
                Arc::clone(&state.correction)
            };
            let app_handle = app.handle().clone();
            let audio_handle = app.handle().clone();
            let audio_runs = Arc::new(move || live_tap_running(&audio_handle.state::<AppState>()));
            let event_correction = Arc::clone(&correction);
            // Emit the same `CorrectionSnapshot` payload as the UI and phone
            // paths so every `correction://changed` listener sees one shape.
            let core = plugin_ipc::IpcCore::new(correction, store, audio_runs);
            let core = Arc::new(core.with_event_sink(Arc::new(move |_status| {
                let snapshot = match event_correction.lock() {
                    Ok(control) => control.snapshot(),
                    Err(poisoned) => poisoned.into_inner().snapshot(),
                };
                correction_commands::emit_correction(&app_handle, &snapshot);
            })));
            match plugin_ipc::PluginIpcServer::start(app.path().app_data_dir()?.as_path(), core) {
                Ok(server) => {
                    app.manage(server);
                }
                Err(error) => {
                    tracing::error!("Neutrafi plugin IPC endpoint is unavailable: {error}");
                }
            }
            // A missing tray (for example Linux without an AppIndicator host)
            // must not stop the app; the main window still works.
            if let Err(error) = tray::install(app) {
                tracing::warn!("Neutrafi tray icon is unavailable: {error}");
            }
            if let Err(error) = osd::install(app) {
                tracing::warn!("Neutrafi volume display is unavailable: {error}");
            }
            media_keys::install(app);
            shortcuts::install(app);
            check_commands::watch_output(app.handle());
            audio_commands::start_at_launch(app.handle());
            if !hidden {
                if let Some(window) = app.get_webview_window("main") {
                    let _ = window.unminimize();
                    let _ = window.show();
                    let _ = window.set_focus();
                }
            }
            Ok(())
        })
        .on_window_event(|window, event| {
            tray::on_window_event(window, event);
            check_commands::on_window_event(window, event);
            shortcuts::on_window_event(window, event);
        })
        .invoke_handler(tauri::generate_handler![
            get_state,
            window_chrome::window_chrome_state,
            #[cfg(target_os = "windows")]
            snap_picker::snap_picker_set_rect,
            app_icons::app_icon,
            set_settings,
            eq_load,
            eq_set_entry,
            eq_audition,
            apply_apo,
            export_apo,
            reset,
            start_audio,
            stop_audio,
            restart_audio,
            audio_status,
            audio_commands::audio_explained,
            profile_list,
            profile_get,
            profile_save,
            profile_delete,
            profile_activate,
            profile_export,
            profile_import,
            profile_create,
            target_sample,
            headphone_import_text,
            correction_commands::get_correction,
            correction_commands::correction_set_enabled,
            correction_commands::correction_set_preview,
            correction_commands::correction_set_bypass,
            correction_commands::correction_set_compare_offset,
            correction_commands::correction_compare_offset_db,
            correction_commands::outputs_sounds,
            correction_commands::outputs_set_target,
            correction_commands::outputs_copy_sound,
            correction_commands::outputs_forget_sound,
            check_commands::check_get,
            check_commands::check_set,
            check_commands::check_clear,
            measure_commands::measure_list_inputs,
            measure_commands::measure_permission_status,
            measure_commands::measure_request_permission,
            measure_commands::measure_default_output,
            measure_commands::measure_level_check,
            measure_commands::measure_start,
            measure_commands::measure_cancel,
            measure_commands::measure_release_devices,
            room_commands::room_import_ir,
            room_commands::room_simulate,
            room_commands::room_design,
            room_commands::room_save_profile,
            room_commands::room_redesign,
            room_commands::room_apply_target,
            room_commands::room_has_design_input,
            room_commands::room_restore_profile,
            room_commands::room_mic_import,
            room_commands::room_phone_transfer,
            room_commands::room_target_catalog,
            room_commands::room_target_curve,
            room_commands::room_target_parse_curve,
            room_commands::room_target_export_curve,
            room_commands::room_analyze_captures,
            room_commands::room_release_survey,
            room_commands::room_export_camilla,
            room_commands::room_export_wav,
            capture_restore_survey,
            capture_release_handles,
            capture_storage_usage,
            capture_storage_clear,
            remote_commands::remote_enable,
            remote_commands::remote_disable,
            remote_commands::remote_status,
            remote_commands::remote_pairing_start,
            remote_commands::remote_survey_start,
            remote_commands::remote_survey_resume,
            remote_commands::remote_survey_stop,
            remote_commands::remote_survey_status,
            remote_commands::remote_survey_capture,
            remote_commands::remote_survey_capture_cancel,
            remote_commands::remote_devices_list,
            remote_commands::remote_devices_revoke,
            remote_commands::room_tracking_start,
            remote_commands::room_tracking_hold,
            remote_commands::room_phone_level_check,
            remote_commands::room_tracking_stop,
            wired_tracking::room_tracking_start_wired,
            remote_commands::remote_view_publish,
            remote_commands::remote_view_clear,
            host_commands::host_app_info,
            host_commands::host_permissions,
            host_commands::host_open_system_settings,
            host_commands::host_open_url,
            host_commands::host_plugin_status,
            host_commands::effect_setup,
            diagnostics_commands::diagnostics_devices,
            diagnostics_commands::diagnostics_play_sweep,
            diagnostics_commands::diagnostics_stop_audio,
            diagnostics_commands::diagnostics_loopback,
            diagnostics_commands::diagnostics_correction,
            diagnostics_commands::diagnostics_app_exclusion,
            diagnostics_commands::diagnostics_survey_roundtrip,
            diagnostics_commands::diagnostics_phone_link,
            diagnostics_commands::diagnostics_report_path,
            diagnostics_commands::diagnostics_export_report,
            diagnostics_commands::diagnostics_report_link,
            diagnostics_commands::diagnostics_pending_crash,
            dropout_counters::diagnostics_dropouts,
            device_commands::outputs_state,
            device_commands::outputs_select_device,
            device_commands::outputs_set_follow_system,
            device_commands::outputs_set_fallback,
            device_commands::outputs_set_priority,
            device_commands::outputs_set_return_when_reappears,
            bit_perfect::outputs_set_bit_perfect_when_off,
            device_commands::outputs_change_sample_rate,
            device_commands::outputs_device_format,
            device_commands::outputs_set_buffer_frames,
            device_commands::outputs_set_bit_depth,
            device_commands::outputs_set_active_route,
            device_commands::outputs_save_route,
            device_commands::outputs_delete_route,
            device_commands::outputs_set_ab_pair,
            device_commands::outputs_switch_ab,
            device_commands::outputs_set_group_destination_muted,
            device_commands::outputs_set_group_destination_trim,
            device_commands::outputs_set_group_playing,
            device_commands::outputs_create_group,
            device_commands::outputs_delete_group,
            device_commands::outputs_set_device_volume,
            device_commands::outputs_set_device_mute,
            volume_control::volume_get,
            volume_control::volume_set,
            volume_control::volume_toggle_mute,
            media_keys::media_keys_status,
            media_keys::media_keys_set_enabled,
            media_keys::media_keys_request_trust,
            shortcuts::shortcuts_state,
            shortcuts::shortcuts_pause,
            launch_at_login::launch_at_login_status,
            launch_at_login::launch_at_login_set,
            config::config_get,
            config::config_set_section,
            config::config_open,
            device_commands::devices_watch_start,
            device_commands::apps_state,
            device_commands::apps_set_level,
            device_commands::apps_set_muted,
            device_commands::apps_set_ducking,
            device_commands::apps_set_duck_level,
            device_commands::apps_add,
            device_commands::apps_pin,
            device_commands::apps_unpin,
            device_commands::apps_hide,
            device_commands::apps_unhide,
            device_commands::apps_remove,
            device_commands::apps_add_exclusion,
            device_commands::apps_remove_exclusion,
            device_commands::apps_sync_exclusions,
            device_commands::apps_activity,
            tray::tray_popover_hide,
            tray::tray_open_main,
            tray::tray_apply_profile,
            tray::tray_close_notice_seen,
            tray::tray_close_notice_accept,
            eq_library_commands::eq_library_list,
            eq_library_commands::eq_library_save,
            eq_library_commands::eq_library_rename,
            eq_library_commands::eq_library_delete,
            eq_library_commands::eq_import_preview,
            eq_online::commands::eq_online_sources,
            eq_online::commands::eq_online_search,
            eq_online::commands::eq_online_fetch,
            eq_library_commands::eq_export,
            eq_library_commands::eq_export_file,
            eq_library_commands::target_export_file,
            ui_errors::log_ui_error
        ])
        .build(tauri::generate_context!())
        .expect("error while building Neutrafi")
        .run(|app, event| {
            // `run` exits the process without returning, so flush the log here.
            if matches!(event, tauri::RunEvent::Exit) {
                // The default output goes back before the process ends.
                #[cfg(any(target_os = "linux", target_os = "windows"))]
                stop_on_exit(app);
                if let Ok(control) = app.state::<AppState>().correction.lock() {
                    control.flush_saved();
                }
                measure_commands::restore_rates_on_exit();
                logging::shutdown();
            }
            tray::on_run_event(app, event);
        });
}

#[cfg(test)]
mod tests;
