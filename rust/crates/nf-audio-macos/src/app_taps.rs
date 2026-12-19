//! Control side of per-application taps: which apps get their own tap, their
//! live gains and auto-ducking, and the layout hook the Objective-C shim calls
//! before the first callback of each pipeline.
//!
//! Only a change to the *set* of tapped apps rebuilds the session; levels,
//! mute and ducking are published live through [`SHARED`].

use crate::app_mix::{tap_input_offsets, AppMixShared, InputStream, MAX_APP_TAPS};
use crate::lock;
use std::collections::BTreeSet;
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::sync::Mutex;

pub(crate) static SHARED: AppMixShared = AppMixShared::new();

/// Bundle per app-tap slot for the staged or running pipeline.
static TAPPED: Mutex<Vec<String>> = Mutex::new(Vec::new());
static CONTROLS: Mutex<AppControls> = Mutex::new(AppControls {
    levels: Vec::new(),
    ducking: false,
    duck_level: 1.0,
    talk_apps: Vec::new(),
});

/// One application with its own level. `gain` is linear and clamped to 2.0.
#[derive(Clone, Debug, PartialEq)]
pub struct AppLevel {
    pub bundle_id: String,
    pub gain: f32,
    pub muted: bool,
}

/// Everything the live engine needs from the Apps settings.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct AppControls {
    pub levels: Vec<AppLevel>,
    pub ducking: bool,
    /// Linear multiplier applied to other apps while a talk app speaks.
    pub duck_level: f32,
    /// Bundle IDs whose audio triggers ducking.
    pub talk_apps: Vec<String>,
}

impl AppControls {
    fn normalized(mut self) -> Self {
        for level in &mut self.levels {
            level.bundle_id = normalize(&level.bundle_id);
        }
        self.levels.retain(|level| !level.bundle_id.is_empty());
        self.talk_apps = self
            .talk_apps
            .iter()
            .map(|bundle| normalize(bundle))
            .filter(|bundle| !bundle.is_empty())
            .collect();
        self
    }

    /// Apps that should have their own tap, in slot order: every app with a
    /// level, then (while ducking) the talk apps whose peaks drive the duck.
    fn wanted(&self) -> Vec<String> {
        let talk = self
            .ducking
            .then_some(&self.talk_apps)
            .into_iter()
            .flatten();
        let mut wanted: Vec<String> = Vec::new();
        for bundle in self.levels.iter().map(|level| &level.bundle_id).chain(talk) {
            if !wanted.contains(bundle) {
                wanted.push(bundle.clone());
            }
        }
        wanted
    }
}

fn normalize(bundle: &str) -> String {
    bundle.trim().to_lowercase()
}

/// Replace the live app controls. Returns true when the set of apps that
/// want a tap changed, which needs a session rebuild.
pub(crate) fn store_controls(controls: AppControls) -> bool {
    let controls = controls.normalized();
    let changed = {
        let mut stored = lock(&CONTROLS);
        let changed = stored.wanted() != controls.wanted();
        *stored = controls;
        changed
    };
    publish_controls();
    changed
}

pub(crate) fn wanted_bundles() -> Vec<String> {
    lock(&CONTROLS).wanted()
}

/// Write every slot's gain, mute and talk flag, plus ducking, to the callback.
fn publish_controls() {
    let controls = lock(&CONTROLS);
    let tapped = lock(&TAPPED);
    for (slot, bundle) in tapped.iter().enumerate().take(MAX_APP_TAPS) {
        let level = controls
            .levels
            .iter()
            .find(|level| &level.bundle_id == bundle);
        SHARED.set_slot(
            slot,
            level.map_or(1.0, |level| level.gain),
            level.is_some_and(|level| level.muted),
            controls.talk_apps.contains(bundle),
        );
    }
    SHARED.set_ducking(controls.ducking, controls.duck_level);
}

/// What one pipeline taps: the process objects left out of the main tap
/// because they are excluded (bypass), and one private tap per app.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct TapPlan {
    pub excluded: Vec<u32>,
    pub apps: Vec<(String, Vec<u32>)>,
}

impl TapPlan {
    /// Every process object the main tap must omit: an app with its own tap
    /// is re-injected through that tap exactly once.
    pub fn main_exclusions(&self) -> Vec<u32> {
        let mut objects: Vec<u32> = self.excluded.clone();
        objects.extend(self.apps.iter().flat_map(|(_, ids)| ids.iter().copied()));
        objects.sort_unstable();
        objects.dedup();
        objects
    }

    pub fn bundles(&self) -> Vec<String> {
        self.apps.iter().map(|(bundle, _)| bundle.clone()).collect()
    }

    /// Fail open: the full plan, then exclusions only, then an unfiltered tap.
    pub fn fallbacks(&self) -> Vec<TapPlan> {
        let mut plans = vec![self.clone()];
        let without_apps = TapPlan {
            excluded: self.excluded.clone(),
            apps: Vec::new(),
        };
        for plan in [without_apps, TapPlan::default()] {
            if plans.last() != Some(&plan) {
                plans.push(plan);
            }
        }
        plans
    }
}

/// Resolve exclusions and wanted apps against `(bundle_id, object_id)` pairs.
/// Exclusion always wins over a per-app level; an app without a process
/// object stays in the main mix; at most [`MAX_APP_TAPS`] apps are tapped.
pub(crate) fn plan_taps(
    excluded: &[String],
    wanted: &[String],
    processes: &[(String, u32)],
) -> TapPlan {
    let resolve = |bundles: &[String]| {
        nf_devices::resolve_exclusion_objects(bundles, processes.iter().cloned()).objects
    };
    let excluded_bundles: BTreeSet<String> =
        excluded.iter().map(|bundle| normalize(bundle)).collect();
    let mut plan = TapPlan {
        excluded: resolve(excluded),
        apps: Vec::new(),
    };
    for bundle in wanted {
        // shortcut: apps beyond MAX_APP_TAPS stay in the main mix until tap capacity grows.
        if plan.apps.len() == MAX_APP_TAPS {
            break;
        }
        let bundle = normalize(bundle);
        if excluded_bundles.contains(&bundle)
            || plan.apps.iter().any(|(tapped, _)| *tapped == bundle)
        {
            continue;
        }
        let mut objects = resolve(std::slice::from_ref(&bundle));
        // A process object can feed only one tap.
        let used = plan.main_exclusions();
        objects.retain(|object| !used.contains(object));
        if !objects.is_empty() {
            plan.apps.push((bundle, objects));
        }
    }
    plan
}

/// Peaks per tapped app since the last poll, in slot order. Control side only.
pub(crate) fn take_peaks() -> Vec<(String, f32)> {
    let tapped = lock(&TAPPED);
    let count = SHARED.slot_count().min(tapped.len());
    (0..count)
        .map(|slot| (tapped[slot].clone(), SHARED.take_peak(slot)))
        .collect()
}

/// Record the slot order for the next pipeline and publish its controls.
pub(crate) fn set_tapped(bundles: Vec<String>) {
    *lock(&TAPPED) = bundles;
    publish_controls();
}

/// Layout hook, called by the shim off the realtime thread: with the
/// aggregate's input streams once its app taps exist and before the IOProc
/// starts, and with null when the pipeline is torn down. Returns 0 when the
/// layout is published.
pub(crate) unsafe extern "C" fn publish_layout(
    streams: *const InputStream,
    count: u32,
    device_streams: u32,
    app_taps: u32,
    sample_rate: f64,
) -> i32 {
    // A panic must not unwind into Objective-C. -1 is the existing rejected
    // layout code, so the start falls back to fewer app taps.
    catch_unwind(AssertUnwindSafe(|| {
        // SAFETY: the caller's contract for `streams` and `count` is passed on.
        unsafe { publish_checked(streams, count, device_streams, app_taps, sample_rate) }
    }))
    .unwrap_or(-1)
}

unsafe fn publish_checked(
    streams: *const InputStream,
    count: u32,
    device_streams: u32,
    app_taps: u32,
    sample_rate: f64,
) -> i32 {
    if streams.is_null() || count == 0 {
        SHARED.unpublish();
        return 0;
    }
    // SAFETY: `streams` points to `count` entries, per the caller contract.
    let streams = unsafe { std::slice::from_raw_parts(streams, count as usize) };
    if app_taps as usize != lock(&TAPPED).len() {
        return -1;
    }
    let Some(offsets) = tap_input_offsets(
        streams,
        device_streams as usize,
        app_taps as usize + 1,
        sample_rate,
    ) else {
        return -2;
    };
    let total = streams.iter().map(|stream| stream.channels).sum();
    publish_controls();
    match SHARED.publish(offsets[0], &offsets[1..], total, sample_rate) {
        Ok(()) => 0,
        Err(_) => -3,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn processes(entries: &[(&str, u32)]) -> Vec<(String, u32)> {
        entries
            .iter()
            .map(|(bundle, object)| (bundle.to_string(), *object))
            .collect()
    }

    fn strings(values: &[&str]) -> Vec<String> {
        values.iter().map(|value| value.to_string()).collect()
    }

    #[test]
    fn apps_get_their_own_tap_and_leave_the_main_tap() {
        let list = processes(&[
            ("com.spotify.client", 10),
            ("com.spotify.client", 11),
            ("com.cockos.reaper", 20),
            ("us.zoom.xos", 30),
        ]);
        let plan = plan_taps(
            &strings(&["com.cockos.reaper"]),
            &strings(&["COM.Spotify.Client", "us.zoom.xos", "com.apple.music"]),
            &list,
        );
        assert_eq!(plan.excluded, vec![20]);
        assert_eq!(
            plan.apps,
            vec![
                ("com.spotify.client".to_string(), vec![10, 11]),
                ("us.zoom.xos".to_string(), vec![30]),
            ],
            "an app with no process object stays in the main mix"
        );
        assert_eq!(plan.main_exclusions(), vec![10, 11, 20, 30]);
    }

    #[test]
    fn exclusion_wins_over_a_per_app_level() {
        let list = processes(&[("com.ableton.live", 5)]);
        let plan = plan_taps(
            &strings(&["com.ableton.live"]),
            &strings(&["com.ableton.live"]),
            &list,
        );
        assert!(plan.apps.is_empty());
        assert_eq!(plan.main_exclusions(), vec![5]);
    }

    #[test]
    fn at_most_sixty_four_apps_are_tapped() {
        let list: Vec<(String, u32)> = (1..=70)
            .map(|index| (format!("com.app.n{index}"), index))
            .collect();
        let wanted: Vec<String> = list.iter().map(|(bundle, _)| bundle.clone()).collect();
        let plan = plan_taps(&[], &wanted, &list);
        assert_eq!(plan.apps.len(), MAX_APP_TAPS);
        assert_eq!(plan.main_exclusions().len(), MAX_APP_TAPS);
    }

    #[test]
    fn fallbacks_drop_app_taps_then_exclusions() {
        let plan = TapPlan {
            excluded: vec![1],
            apps: vec![("a.b".to_string(), vec![2])],
        };
        let fallbacks = plan.fallbacks();
        assert_eq!(fallbacks.len(), 3);
        assert_eq!(fallbacks[1].main_exclusions(), vec![1]);
        assert_eq!(fallbacks[2], TapPlan::default());
        assert_eq!(TapPlan::default().fallbacks(), vec![TapPlan::default()]);
    }

    #[test]
    fn talk_apps_are_tapped_only_while_ducking() {
        let mut controls = AppControls {
            levels: vec![AppLevel {
                bundle_id: " Com.Spotify.Client ".to_string(),
                gain: 0.5,
                muted: false,
            }],
            ducking: false,
            duck_level: 0.35,
            talk_apps: strings(&["us.zoom.xos", "com.spotify.client"]),
        }
        .normalized();
        assert_eq!(controls.wanted(), strings(&["com.spotify.client"]));
        controls.ducking = true;
        assert_eq!(
            controls.wanted(),
            strings(&["com.spotify.client", "us.zoom.xos"])
        );
    }

    #[test]
    fn layout_hook_matches_the_staged_slots_and_rejects_ambiguity() {
        let stream = |channels| InputStream {
            channels,
            float32: 1,
            sample_rate: 48_000.0,
        };
        set_tapped(strings(&["com.spotify.client"]));
        // The device stream count must match the stream layout.
        let wrong_count = [stream(2), stream(2), stream(2)];
        assert_ne!(
            // SAFETY: `wrong_count` is a local array of three records, and `publish_layout`
            // reads `count` (three) of them.
            unsafe { publish_layout(wrong_count.as_ptr(), 3, 0, 1, 48_000.0) },
            0
        );
        // A device stream does not need to look like a tap.
        let device = [stream(1), stream(2), stream(2)];
        assert_eq!(
            // SAFETY: `device` is a local array of three records, matching the count passed.
            unsafe { publish_layout(device.as_ptr(), 3, 1, 1, 48_000.0) },
            0
        );
        assert!(SHARED.is_published());
        // SAFETY: a null list with count 0 is the no-plan case, which `publish_layout`
        // answers before it reads any pointer.
        assert_eq!(unsafe { publish_layout(std::ptr::null(), 0, 0, 0, 0.0) }, 0);
        assert!(!SHARED.is_published());
        // One loopback device input that looks like a tap, then main and app taps.
        let good = [stream(2), stream(2), stream(2)];
        assert_eq!(
            // SAFETY: `good` is a local array of three records, matching the count passed.
            unsafe { publish_layout(good.as_ptr(), 3, 1, 1, 48_000.0) },
            0
        );
        assert!(SHARED.is_published());
        // SAFETY: a null list with count 0 is the no-plan case, which `publish_layout` answers
        // before it reads any pointer.
        assert_eq!(unsafe { publish_layout(std::ptr::null(), 0, 0, 0, 0.0) }, 0);
        assert!(!SHARED.is_published());
        set_tapped(Vec::new());
    }
}
