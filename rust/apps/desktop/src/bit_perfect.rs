//! Bit-perfect when Neutrafi is off (macOS and Linux). With the setting on and
//! the main switch off, Neutrafi stops its live engine, which releases the tap and
//! the aggregate device, so apps reach the output without Neutrafi in the
//! path. A group and a route that moves or changes the sound need Neutrafi
//! there, so it stays then. Turning Neutrafi on, or the setting off, starts the
//! engine again through the same `start_audio` command the UI uses.

use crate::{AppHandle, AppState, Manager};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;
use tauri::Emitter;

/// True while the setting and the main switch ask Neutrafi to step aside. Read by
/// the status and Apps commands and by `start_audio`, which refuses to start.
static STEPPED_ASIDE: AtomicBool = AtomicBool::new(false);
/// True when live audio must run once Neutrafi is back in the audio path
/// (switched on, the setting off or another route): stepping aside stopped it
/// or refused it.
static RESUME: AtomicBool = AtomicBool::new(false);
/// One `apply` at a time: quick toggles must not interleave a stop and a start.
static APPLY: Mutex<()> = Mutex::new(());

#[derive(Debug, PartialEq, Eq)]
enum Step {
    Stop,
    Start,
    Stay,
}

fn next_step(resume: &AtomicBool, aside: bool, running: bool) -> Step {
    if !aside {
        // Turning Neutrafi on does not start audio by itself.
        if resume.swap(false, Ordering::AcqRel) {
            return Step::Start;
        }
    } else if running {
        resume.store(true, Ordering::Release);
        return Step::Stop;
    }
    Step::Stay
}

/// Whether this platform runs a live engine that can step aside: macOS and Linux.
pub(crate) const LIVE_ENGINE: bool = cfg!(any(target_os = "macos", target_os = "linux"));

/// The step-aside rule. Pure so every platform runs the same check. The route
/// is asked last: that takes a question to the system.
fn steps_aside(
    setting: bool,
    switch_on: bool,
    live_engine: bool,
    route_is_plain: impl FnOnce() -> bool,
) -> bool {
    setting && !switch_on && live_engine && route_is_plain()
}

/// The rule for the settings and the output of this moment. Blocking.
fn aside_now(app: &AppHandle) -> bool {
    steps_aside(
        crate::config::manager(app)
            .config()
            .outputs
            .bit_perfect_when_off,
        crate::audio_commands::switch_is_on(&app.state::<AppState>()),
        LIVE_ENGINE,
        // Only Neutrafi can play a group.
        || {
            crate::device_commands::running_group_id().is_none()
                && crate::correction_commands::route_in_use(app).is_plain()
        },
    )
}

pub(crate) fn stepped_aside() -> bool {
    STEPPED_ASIDE.load(Ordering::Acquire)
}

/// Whether `start_audio` must refuse. Reads the setting and the switch now, not
/// the flag `sync` sets later, so a switch-on never races its own start.
pub(crate) async fn blocks_start(app: &AppHandle) -> bool {
    let app = app.clone();
    tauri::async_runtime::spawn_blocking(move || aside_now(&app))
        .await
        .unwrap_or(false)
}

/// Move the live path to match the setting, the main switch and the route in use.
/// Runs on a blocking task, so callers may hold the correction lock when they
/// call it.
pub(crate) fn sync(app: &AppHandle) {
    let app = app.clone();
    tauri::async_runtime::spawn_blocking(move || apply(&app));
}

/// A start was refused because Neutrafi is out of the audio path. Start audio
/// once it is back.
pub(crate) fn start_later(app: &AppHandle) {
    RESUME.store(true, Ordering::Release);
    // It may be back already.
    sync(app);
}

fn apply(app: &AppHandle) {
    let _serial = APPLY
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let aside = aside_now(app);
    let previous = STEPPED_ASIDE.swap(aside, Ordering::AcqRel);
    let running = {
        // A start under way has no session to stop yet, so wait for it.
        let _no_start = aside.then(|| crate::audio_start::one_at_a_time().blocking_lock());
        crate::live_tap_running(&app.state::<AppState>())
    };
    match next_step(&RESUME, aside, running) {
        Step::Stop => {
            let _ = tauri::async_runtime::block_on(crate::stop_audio(app.clone(), app.state()));
        }
        Step::Start => {
            if let Err(error) =
                tauri::async_runtime::block_on(crate::start_audio(app.clone(), app.state()))
            {
                tracing::warn!("Could not restart system audio: {}", error.message);
            }
        }
        Step::Stay => {}
    }
    // Without running audio nothing else tells the windows and the tray.
    if previous != aside {
        let _ = app.emit(crate::tray::AUDIO_EVENT, ());
        crate::device_commands::emit_apps_changed(app);
        crate::tray::refresh(app);
    }
}

#[tauri::command]
pub async fn outputs_set_bit_perfect_when_off(
    app: AppHandle,
    enabled: bool,
) -> Result<(), crate::CommandError> {
    let mut outputs = crate::config::manager(&app).config().outputs;
    outputs.bit_perfect_when_off = enabled;
    crate::config::save_section(&app, "outputs", &outputs)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::{next_step, steps_aside, Step, LIVE_ENGINE};
    use nf_live::{Route, RouteMode};
    use std::sync::atomic::{AtomicBool, Ordering};

    #[test]
    fn leaving_step_aside_restarts_only_audio_it_stopped_or_refused() {
        let resume = AtomicBool::new(false);
        assert_eq!(next_step(&resume, false, true), Step::Stay);
        assert_eq!(next_step(&resume, true, false), Step::Stay);
        assert_eq!(next_step(&resume, false, false), Step::Stay, "none ran");

        assert_eq!(next_step(&resume, true, true), Step::Stop);
        assert_eq!(next_step(&resume, true, false), Step::Stay);
        assert_eq!(next_step(&resume, false, false), Step::Start);
        assert_eq!(next_step(&resume, false, false), Step::Stay, "only once");

        // The switch went off during a sweep, and its end asked for audio.
        resume.store(true, Ordering::Release);
        assert_eq!(next_step(&resume, true, false), Step::Stay);
        assert_eq!(next_step(&resume, false, false), Step::Start);
    }

    #[test]
    fn steps_aside_only_with_a_live_engine_setting_on_and_correction_off() {
        let steps_aside = |setting, on, engine| steps_aside(setting, on, engine, || true);
        assert!(steps_aside(true, false, true));
        assert!(!steps_aside(false, false, true));
        assert!(!steps_aside(true, true, true));
        assert!(!steps_aside(true, false, false));
        assert!(!steps_aside(false, true, false));
    }

    #[test]
    fn a_route_that_changes_the_sound_keeps_neutrafi_in_the_path() {
        let plain = Route::default();
        let changed = [
            Route {
                channels: [2, 3],
                ..plain
            },
            Route {
                mode: RouteMode::Swap,
                ..plain
            },
            Route {
                trim_db: -0.1,
                ..plain
            },
            Route {
                balance: 1,
                ..plain
            },
        ];
        assert!(steps_aside(true, false, true, || plain.is_plain()));
        for route in changed {
            assert!(
                !steps_aside(true, false, true, || route.is_plain()),
                "{route:?}"
            );
        }
    }

    #[test]
    fn linux_and_macos_step_aside_and_windows_does_not() {
        assert_eq!(
            LIVE_ENGINE,
            cfg!(any(target_os = "macos", target_os = "linux"))
        );
    }
}
