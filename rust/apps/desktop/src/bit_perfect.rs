//! Bit-perfect when Neutrafi is off (macOS and Linux). With the setting on and
//! the main switch off, Neutrafi stops its live engine, which releases the tap and
//! the aggregate device, so apps reach the output without Neutrafi in the
//! path. A group, a route that moves or changes the sound, and a volume or mute
//! that the output has no control for need Neutrafi there, so it stays then.
//! Turning Neutrafi on, or the setting off, starts the engine again through the
//! same `start_audio` command the UI uses. So does turning down the volume of an
//! output that has none of its own.

use crate::{AppHandle, AppState, Manager};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, PoisonError};
use std::time::{Duration, Instant};

/// True while the setting and the main switch ask Neutrafi to step aside. Read by
/// the status and Apps commands and by `start_audio`, which refuses to start.
static STEPPED_ASIDE: AtomicBool = AtomicBool::new(false);
/// True when live audio must run once Neutrafi is back in the audio path
/// (switched on, the setting off or another route): stepping aside stopped it
/// or refused it.
static RESUME: AtomicBool = AtomicBool::new(false);
/// True while Neutrafi starts because it is back in the audio path.
static RETURNING: AtomicBool = AtomicBool::new(false);
static LOWERED: Mutex<Lowered> = Mutex::new(Lowered {
    now: false,
    since: None,
});
/// One `apply` at a time: quick toggles must not interleave a stop and a start.
static APPLY: Mutex<()> = Mutex::new(());

#[derive(Debug, PartialEq, Eq)]
enum Step {
    Stop,
    Start,
    Stay,
}

/// Whether the software volume or mute lowers the sound, and since when it does or
/// does not. `since` is empty before the first change.
struct Lowered {
    now: bool,
    since: Option<Instant>,
}

impl Lowered {
    /// How long the volume must stay at 100 % before Neutrafi goes. A drag can
    /// pass 100 % many times, and each way out and back is heard.
    const REST: Duration = Duration::from_secs(2);

    /// True when the volume passed 100 %, up or down.
    fn note(&mut self, lowered: bool, at: Instant) -> bool {
        let passed = self.now != lowered;
        if passed {
            *self = Self {
                now: lowered,
                since: Some(at),
            };
        }
        passed
    }

    /// How much longer Neutrafi must stay. Empty while the volume needs it.
    fn rests_in(&self, at: Instant) -> Option<Duration> {
        let rested = self.since.map(|since| at.duration_since(since));
        (!self.now)
            .then(|| rested.map_or(Duration::ZERO, |rested| Self::REST.saturating_sub(rested)))
    }
}

/// `volume_waits`: a volume was set while Neutrafi was out of the audio path, and
/// nothing else brings it to the output.
fn next_step(resume: &AtomicBool, aside: bool, running: bool, volume_waits: bool) -> Step {
    if !aside {
        // Turning Neutrafi on does not start audio by itself.
        if resume.swap(false, Ordering::AcqRel) || (volume_waits && !running) {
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

/// The step-aside rule. Pure so every platform runs the same check. The volume
/// and the route are asked last: that takes a question to the system.
fn steps_aside(
    setting: bool,
    switch_on: bool,
    live_engine: bool,
    volume_is_plain: impl FnOnce() -> bool,
    route_is_plain: impl FnOnce() -> bool,
) -> bool {
    setting && !switch_on && live_engine && volume_is_plain() && route_is_plain()
}

/// The rule for the settings and the output of this moment. Blocking.
fn aside_now(app: &AppHandle) -> bool {
    steps_aside(
        setting_is_on(app),
        crate::audio_commands::switch_is_on(&app.state::<AppState>()),
        LIVE_ENGINE,
        || volume_is_plain(app),
        // Only Neutrafi can play a group.
        || {
            crate::device_commands::running_group_id().is_none()
                && crate::correction_commands::route_in_use(app).is_plain()
        },
    )
}

fn setting_is_on(app: &AppHandle) -> bool {
    crate::config::manager(app)
        .config()
        .outputs
        .bit_perfect_when_off
}

/// Whether the software volume and mute leave the sound as it is, and rest there.
/// While they do not rest yet, the rule is asked again when they should. Blocking.
fn volume_is_plain(app: &AppHandle) -> bool {
    let state = app.state::<AppState>();
    // Reads which controls the output in use has of its own.
    crate::volume_control::current_in(&state);
    match note_volume(&state).1 {
        Some(Duration::ZERO) => true,
        Some(left) => {
            let app = app.clone();
            tauri::async_runtime::spawn_blocking(move || {
                std::thread::sleep(left);
                apply(&app);
            });
            false
        }
        None => false,
    }
}

/// Whether the volume passed 100 % just now, and how it rests there.
fn note_volume(state: &AppState) -> (bool, Option<Duration>) {
    let mut lowered = LOWERED.lock().unwrap_or_else(PoisonError::into_inner);
    let at = Instant::now();
    (lowered.note(volume_lowers(state), at), lowered.rests_in(at))
}

fn volume_lowers(state: &AppState) -> bool {
    state
        .correction
        .lock()
        .is_ok_and(|control| control.software_volume_lowers())
}

/// The volume, the mute or the output changed: the rule may say something else
/// now. Callers may hold the correction lock.
pub(crate) fn volume_changed(app: &AppHandle) {
    if !LIVE_ENGINE {
        return;
    }
    let app = app.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let state = app.state::<AppState>();
        let (passed, _) = note_volume(&state);
        if passed || (stepped_aside() && volume_lowers(&state)) {
            apply(&app);
        }
    });
}

/// Whether the volume of the output in use is only right with Neutrafi in the
/// audio path, although the main switch is off. Blocking.
pub(crate) fn volume_needs_audio(app: &AppHandle) -> bool {
    if !LIVE_ENGINE || !setting_is_on(app) {
        return false;
    }
    let state = app.state::<AppState>();
    // Reads which controls the output in use has of its own.
    crate::volume_control::current_in(&state);
    volume_lowers(&state)
}

/// Whether a lower volume or a mute brings Neutrafi back into the audio path, or
/// does so right now. Then no volume control may refuse.
pub(crate) fn comes_back() -> bool {
    stepped_aside() || RETURNING.load(Ordering::Acquire)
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
    let _serial = APPLY.lock().unwrap_or_else(PoisonError::into_inner);
    let aside = aside_now(app);
    let volume_waits =
        !aside && stepped_aside() && note_volume(&app.state::<AppState>()).1.is_none();
    // Set first, so that a drag which brings Neutrafi back is not refused halfway.
    RETURNING.store(volume_waits, Ordering::Release);
    let previous = STEPPED_ASIDE.swap(aside, Ordering::AcqRel);
    let running = {
        // A start under way has no session to stop yet, so wait for it.
        let _no_start = aside.then(|| crate::audio_start::one_at_a_time().blocking_lock());
        crate::live_tap_running(&app.state::<AppState>())
    };
    match next_step(&RESUME, aside, running, volume_waits) {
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
    RETURNING.store(false, Ordering::Release);
    // Without running audio nothing else tells the windows and the tray.
    if previous != aside {
        crate::tray::audio_changed(app);
    }
}

#[tauri::command]
pub async fn outputs_set_bit_perfect_when_off(
    app: AppHandle,
    enabled: bool,
) -> Result<(), crate::CommandError> {
    crate::config::change_outputs(&app, |outputs| outputs.bit_perfect_when_off = enabled)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::{next_step, steps_aside, Lowered, Step, LIVE_ENGINE, STEPPED_ASIDE};
    use crate::correction_commands::CorrectionControl;
    use nf_live::{Route, RouteMode};
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::time::{Duration, Instant};

    #[test]
    fn leaving_step_aside_restarts_only_audio_it_stopped_or_refused() {
        let next_step = |resume: &_, aside, running| next_step(resume, aside, running, false);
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
        let steps_aside = |setting, on, engine| steps_aside(setting, on, engine, || true, || true);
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
        assert!(steps_aside(true, false, true, || true, || plain.is_plain()));
        for route in changed {
            assert!(
                !steps_aside(true, false, true, || true, || route.is_plain()),
                "{route:?}"
            );
        }
    }

    #[test]
    fn a_volume_that_only_neutrafi_applies_keeps_it_in_the_path() {
        let control = CorrectionControl::default();
        let aside = |control: &CorrectionControl| {
            let volume_is_plain = || !control.software_volume_lowers();
            steps_aside(true, false, true, volume_is_plain, || true)
        };
        assert!(aside(&control), "100 %");
        control.set_software_volume(0.4).unwrap();
        assert!(!aside(&control), "below 100 %");
        control.set_software_volume(1.0).unwrap();
        control.set_software_muted(true);
        assert!(!aside(&control), "muted");

        control.set_software_volume(0.4).unwrap();
        control.set_hardware_controls(true, true);
        assert!(aside(&control), "the output has its own volume and mute");
    }

    #[test]
    fn a_drag_past_full_volume_takes_neutrafi_out_of_the_path_only_when_it_rests() {
        let start = Instant::now();
        let at = |tenths: u64| start + Duration::from_millis(tenths * 100);
        let mut volume = Lowered {
            now: false,
            since: None,
        };
        assert_eq!(volume.rests_in(start), Some(Duration::ZERO), "at launch");

        // The knob goes to 100 %, back and to 100 % again.
        for (tenths, lowered) in [(0, true), (5, false), (8, true), (10, false)] {
            assert!(volume.note(lowered, at(tenths)));
            assert_ne!(volume.rests_in(at(tenths)), Some(Duration::ZERO));
        }
        assert!(!volume.note(false, at(20)), "it stays at 100 %");
        assert_eq!(volume.rests_in(at(20)), Some(Duration::from_secs(1)));
        assert_eq!(volume.rests_in(at(30)), Some(Duration::ZERO));

        assert!(volume.note(true, at(40)));
        assert_eq!(
            volume.rests_in(at(400)),
            None,
            "it never leaves below 100 %"
        );
    }

    #[test]
    fn a_volume_set_out_of_the_path_is_taken_and_brings_neutrafi_back() {
        let state = crate::AppState::default();
        STEPPED_ASIDE.store(true, Ordering::Release);
        let taken = crate::volume_control::volume_active_in(&state);
        STEPPED_ASIDE.store(false, Ordering::Release);
        assert!(taken);

        // Also when no audio ran before Neutrafi left.
        let resume = AtomicBool::new(false);
        assert_eq!(next_step(&resume, false, false, true), Step::Start);
        assert_eq!(next_step(&resume, false, true, true), Step::Stay);
    }

    #[test]
    fn linux_and_macos_step_aside_and_windows_does_not() {
        assert_eq!(
            LIVE_ENGINE,
            cfg!(any(target_os = "macos", target_os = "linux"))
        );
    }
}
