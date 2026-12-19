//! Real Apps and Outputs plumbing for the Tauri shell.
//!
//! `nf-devices` owns CoreAudio. This module owns the product model the two
//! pages need: persisted routes, groups, per-output default profiles, the
//! per-app exclusion list and the saved app/ducking preferences. Every command
//! returns the same complete state shape the browser mock uses, so the React
//! layer switches between mock and host without branching its rendering.
//!
//! Everything here is macOS-first. On Windows/Linux the backend reports
//! Unsupported and the command surfaces that error instead of faking success.

use crate::profile_store::ProfileStore;
use crate::{AppState, CommandError, ProfileList};
use nf_devices::{
    AudioDevice, AudioProcess, CoalesceSink, Coalescer, DeviceError, DeviceService,
    ProcessAudioCapability, Transport,
};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashSet};
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};
use std::time::Duration;
use tauri::{AppHandle, Emitter, Manager, State};

mod app_commands;
mod app_levels;
mod apps_state;
mod format_commands;
mod group_engine;
mod groups;
mod output_commands;
mod outputs;
mod route_commands;
mod routes;
mod service;
mod settings;
mod types;
mod volume;

pub use app_commands::__cmd__apps_activity;
pub use app_commands::__cmd__apps_add;
pub use app_commands::__cmd__apps_add_exclusion;
pub use app_commands::__cmd__apps_hide;
pub use app_commands::__cmd__apps_pin;
pub use app_commands::__cmd__apps_remove;
pub use app_commands::__cmd__apps_remove_exclusion;
pub use app_commands::__cmd__apps_set_duck_level;
pub use app_commands::__cmd__apps_set_ducking;
pub use app_commands::__cmd__apps_set_level;
pub use app_commands::__cmd__apps_set_muted;
pub use app_commands::__cmd__apps_state;
pub use app_commands::__cmd__apps_sync_exclusions;
pub use app_commands::__cmd__apps_unhide;
pub use app_commands::__cmd__apps_unpin;
pub use app_commands::__tauri_command_name_apps_activity;
pub use app_commands::__tauri_command_name_apps_add;
pub use app_commands::__tauri_command_name_apps_add_exclusion;
pub use app_commands::__tauri_command_name_apps_hide;
pub use app_commands::__tauri_command_name_apps_pin;
pub use app_commands::__tauri_command_name_apps_remove;
pub use app_commands::__tauri_command_name_apps_remove_exclusion;
pub use app_commands::__tauri_command_name_apps_set_duck_level;
pub use app_commands::__tauri_command_name_apps_set_ducking;
pub use app_commands::__tauri_command_name_apps_set_level;
pub use app_commands::__tauri_command_name_apps_set_muted;
pub use app_commands::__tauri_command_name_apps_state;
pub use app_commands::__tauri_command_name_apps_sync_exclusions;
pub use app_commands::__tauri_command_name_apps_unhide;
pub use app_commands::__tauri_command_name_apps_unpin;
#[cfg(test)]
use app_commands::add_app;
pub use app_commands::apps_activity;
pub use app_commands::apps_add;
pub use app_commands::apps_add_exclusion;
pub use app_commands::apps_hide;
pub use app_commands::apps_pin;
pub use app_commands::apps_remove;
pub use app_commands::apps_remove_exclusion;
pub use app_commands::apps_set_duck_level;
pub use app_commands::apps_set_ducking;
pub use app_commands::apps_set_level;
pub use app_commands::apps_set_muted;
pub use app_commands::apps_state;
pub use app_commands::apps_sync_exclusions;
pub use app_commands::apps_unhide;
pub use app_commands::apps_unpin;
#[cfg(test)]
use app_commands::require_ducking;
use app_levels::name_from_identifier;
#[cfg(test)]
use app_levels::resolve_app_identifier;
use app_levels::resolve_app_name;
use app_levels::set_app_level;
pub(crate) use app_levels::set_app_level_target;
use app_levels::set_app_muted;
pub(crate) use app_levels::set_app_muted_target;
use app_levels::validate_identifier;
use apps_state::app_command;
#[cfg(test)]
use apps_state::app_level_status;
#[cfg(test)]
use apps_state::apply_app_change;
pub(crate) use apps_state::apply_apps_config;
use apps_state::apps_config_command;
pub(crate) use apps_state::apps_state_for;
use apps_state::build_apps_state;
pub(crate) use apps_state::emit_apps_changed;
#[cfg(all(target_os = "macos", test))]
use apps_state::live_app_controls;
use apps_state::sync_live_apps;
pub use format_commands::__cmd__outputs_device_format;
pub use format_commands::__cmd__outputs_set_bit_depth;
pub use format_commands::__cmd__outputs_set_buffer_frames;
pub use format_commands::__tauri_command_name_outputs_device_format;
pub use format_commands::__tauri_command_name_outputs_set_bit_depth;
pub use format_commands::__tauri_command_name_outputs_set_buffer_frames;
pub use format_commands::outputs_device_format;
pub use format_commands::outputs_set_bit_depth;
pub use format_commands::outputs_set_buffer_frames;
use group_engine::reconcile_after_device_change;
use group_engine::reconcile_group_playback;
pub(crate) use group_engine::running_group_id;
#[cfg(target_os = "macos")]
use group_engine::start_group_engine;
#[cfg(not(target_os = "macos"))]
use group_engine::start_group_engine;
use group_engine::stop_group_engine;
pub(crate) use group_engine::stop_group_on_exit;
pub use groups::__cmd__outputs_create_group;
pub use groups::__cmd__outputs_delete_group;
pub use groups::__cmd__outputs_set_ab_pair;
pub use groups::__cmd__outputs_set_group_destination_muted;
pub use groups::__cmd__outputs_set_group_destination_trim;
pub use groups::__cmd__outputs_set_group_playing;
pub use groups::__cmd__outputs_switch_ab;
pub use groups::__tauri_command_name_outputs_create_group;
pub use groups::__tauri_command_name_outputs_delete_group;
pub use groups::__tauri_command_name_outputs_set_ab_pair;
pub use groups::__tauri_command_name_outputs_set_group_destination_muted;
pub use groups::__tauri_command_name_outputs_set_group_destination_trim;
pub use groups::__tauri_command_name_outputs_set_group_playing;
pub use groups::__tauri_command_name_outputs_switch_ab;
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
#[cfg(any(target_os = "macos", test))]
use groups::group_change;
#[cfg(test)]
use groups::group_targets;
#[cfg(test)]
use groups::group_trim;
pub use groups::outputs_create_group;
pub use groups::outputs_delete_group;
pub use groups::outputs_set_ab_pair;
pub use groups::outputs_set_group_destination_muted;
pub use groups::outputs_set_group_destination_trim;
pub use groups::outputs_set_group_playing;
pub use groups::outputs_switch_ab;
#[cfg(test)]
use groups::resolve_group;
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
#[cfg(any(target_os = "macos", test))]
use groups::GroupChange;
use groups::GroupTarget;
pub use output_commands::__cmd__outputs_change_sample_rate;
pub use output_commands::__cmd__outputs_select_device;
pub use output_commands::__cmd__outputs_set_active_route;
pub use output_commands::__cmd__outputs_set_default_profile;
pub use output_commands::__cmd__outputs_set_fallback;
pub use output_commands::__cmd__outputs_set_follow_system;
pub use output_commands::__cmd__outputs_set_priority;
pub use output_commands::__cmd__outputs_set_return_when_reappears;
pub use output_commands::__cmd__outputs_state;
pub use output_commands::__tauri_command_name_outputs_change_sample_rate;
pub use output_commands::__tauri_command_name_outputs_select_device;
pub use output_commands::__tauri_command_name_outputs_set_active_route;
pub use output_commands::__tauri_command_name_outputs_set_default_profile;
pub use output_commands::__tauri_command_name_outputs_set_fallback;
pub use output_commands::__tauri_command_name_outputs_set_follow_system;
pub use output_commands::__tauri_command_name_outputs_set_priority;
pub use output_commands::__tauri_command_name_outputs_set_return_when_reappears;
pub use output_commands::__tauri_command_name_outputs_state;
pub use output_commands::outputs_change_sample_rate;
pub use output_commands::outputs_select_device;
pub use output_commands::outputs_set_active_route;
pub use output_commands::outputs_set_default_profile;
pub use output_commands::outputs_set_fallback;
pub use output_commands::outputs_set_follow_system;
pub use output_commands::outputs_set_priority;
pub use output_commands::outputs_set_return_when_reappears;
pub use output_commands::outputs_state;
pub(crate) use output_commands::select_output;
pub(crate) use output_commands::select_output_automatic;
pub(crate) use output_commands::select_output_blocking;
pub(crate) use output_commands::step_output;
#[cfg(test)]
use outputs::build_outputs_state;
use outputs::finish_output_change;
pub(crate) use outputs::neighbor_output;
use outputs::output_command;
use outputs::output_command_with_store;
pub(crate) use outputs::outputs_state_for;
pub use route_commands::__cmd__outputs_delete_route;
pub use route_commands::__cmd__outputs_save_route;
pub use route_commands::__tauri_command_name_outputs_delete_route;
pub use route_commands::__tauri_command_name_outputs_save_route;
pub use route_commands::outputs_delete_route;
pub use route_commands::outputs_save_route;
use routes::activate_device_profile;
use routes::apply_route_id;
use routes::default_route_for;
use routes::output_device;
use routes::profile_choices;
use routes::route_unavailable;
use routes::route_with_id;
use routes::seed_route_for_device;
use routes::seed_routes;
use routes::unique_id;
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
#[cfg(any(target_os = "macos", test))]
use service::activity_percent;
use service::activity_supported;
pub(crate) use service::service;
use service::settings_guard;
use service::volume_coalescer;
pub use service::AppActivity;
use service::BackendVolumeSink;
use service::SettingsError;
use settings::apps_settings_path;
use settings::device_settings_path;
use settings::AppsSettings;
use settings::DeviceSettings;
use settings::StoredAppLevel;
use settings::StoredDestination;
use settings::StoredGroup;
use settings::StoredRoute;
use types::app_color;
pub(crate) use types::transport_label;
pub use types::AppsCapabilities;
pub use types::AppsState;
pub use types::DeviceCapabilities;
pub use types::OutputCapabilities;
pub use types::OutputsState;
pub use types::ProfileChoice;
pub use types::RateMismatch;
pub use types::UiAppLevel;
pub use types::UiDestination;
pub use types::UiDevice;
pub use types::UiExclusion;
pub use types::UiGroup;
pub use types::UiRoute;
pub use types::UiRunningApp;
pub use volume::__cmd__devices_watch_start;
pub use volume::__cmd__outputs_set_device_mute;
pub use volume::__cmd__outputs_set_device_volume;
pub use volume::__cmd__software_volume_get;
pub use volume::__cmd__software_volume_set;
pub use volume::__tauri_command_name_devices_watch_start;
pub use volume::__tauri_command_name_outputs_set_device_mute;
pub use volume::__tauri_command_name_outputs_set_device_volume;
pub use volume::__tauri_command_name_software_volume_get;
pub use volume::__tauri_command_name_software_volume_set;
pub use volume::devices_watch_start;
pub(crate) use volume::launch_at_login_applied;
pub(crate) use volume::media_keys_prompted_build;
pub use volume::outputs_set_device_mute;
pub use volume::outputs_set_device_volume;
pub(crate) use volume::restore_software_volume;
pub(crate) use volume::save_launch_at_login_applied;
pub(crate) use volume::save_media_keys_prompted_build;
pub(crate) use volume::save_software_volume;
pub use volume::software_volume_get;
pub use volume::software_volume_set;
pub(crate) use volume::{save_tray_close_notice_shown, tray_close_notice_shown};

pub(crate) const DEVICE_EVENT: &str = "device://changed";
const APPS_EVENT: &str = "apps://changed";

static SERVICE: OnceLock<DeviceService> = OnceLock::new();
static SETTINGS_LOCK: Mutex<()> = Mutex::new(());
static WATCHER: OnceLock<()> = OnceLock::new();
static VOLUME_COALESCER: OnceLock<Coalescer<BackendVolumeSink>> = OnceLock::new();

#[cfg(test)]
mod tests;
