//! Tap exclusions and the per-app tap plan for the live backend: the saved
//! bundle list, its resolution to HAL process objects and the staging of the
//! plan into the shim.

use crate::app_taps::{self, TapPlan};
use crate::shim::{
    nf_live_exclusions_supported, nf_live_set_app_taps, nf_live_tap_description_probe,
};
use crate::watcher::wake_watcher;
use crate::{c_string, last_error, list_processes, lock, mix_callback, MacAudioError};
use std::collections::BTreeSet;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;

/// True while the running session wanted app taps but runs without them.
pub(crate) static APP_TAPS_DEGRADED: AtomicBool = AtomicBool::new(false);
/// Bundle IDs the live tap should leave out of capture. Updated by the app
/// commands; the running session wakes and rebuilds when this changes.
pub(crate) static EXCLUSIONS: Mutex<Vec<String>> = Mutex::new(Vec::new());
/// Snapshot of the saved exclusion list, normalised and sorted.
pub fn excluded_bundles() -> Vec<String> {
    lock(&EXCLUSIONS).clone()
}

/// Replace the saved exclusion list and wake a running session.
pub fn set_excluded_bundles<I>(bundles: I)
where
    I: IntoIterator<Item = String>,
{
    let next: Vec<String> = bundles
        .into_iter()
        .map(|bundle| bundle.trim().to_lowercase())
        .filter(|bundle| !bundle.is_empty())
        .collect::<BTreeSet<_>>()
        .into_iter()
        .collect();
    let changed = {
        let mut stored = lock(&EXCLUSIONS);
        let changed = *stored != next;
        *stored = next;
        changed
    };
    if changed {
        wake_watcher();
    }
}
pub(crate) fn note_applied(wanted: &TapPlan, applied: &TapPlan) {
    APP_TAPS_DEGRADED.store(applied.apps != wanted.apps, Ordering::Relaxed);
}
/// True when this macOS build can exclude processes from the tap.
pub fn exclusions_supported() -> bool {
    // SAFETY: the shim takes no pointers and returns a bool from an `@available` check
    // (macOS 14.4), so there is no precondition.
    unsafe { nf_live_exclusions_supported() }
}
/// Build (but do not create) the tap description for a set of process objects.
///
/// This is the integration-test probe: it exercises the real
/// `CATapDescription` initializer without asking for TCC and without starting
/// an IOProc.
pub fn probe_tap_description(process_objects: &[u32]) -> Result<(), MacAudioError> {
    let mut err = [0_i8; 512];
    // SAFETY: the shim copies `process_objects` into its own array, reading `len` entries
    // while it builds the description. `err` is a 512-byte local that the shim NUL-terminates.
    let code = unsafe {
        nf_live_tap_description_probe(
            process_objects.as_ptr(),
            process_objects.len() as u32,
            err.as_mut_ptr(),
            err.len(),
        )
    };
    if code == 0 {
        Ok(())
    } else {
        Err(MacAudioError::CoreAudio(last_error(&err)))
    }
}
/// Resolve the exclusions and the apps that want their own tap.
pub(crate) fn current_plan(excluded: &[String]) -> Result<TapPlan, MacAudioError> {
    let processes: Vec<(String, u32)> = list_processes()?
        .into_iter()
        .map(|process| (c_string(&process.bundle_id), process.object_id))
        .collect();
    Ok(app_taps::plan_taps(
        excluded,
        &app_taps::wanted_bundles(),
        &processes,
    ))
}

/// Process objects for the excluded bundles, for group playback's tap.
pub(crate) fn resolve_bundles(bundles: &[String]) -> Result<Vec<u32>, MacAudioError> {
    let processes = list_processes()?
        .into_iter()
        .map(|process| (c_string(&process.bundle_id), process.object_id));
    Ok(nf_devices::resolve_exclusion_objects(bundles, processes).objects)
}

/// Hand the plan's app taps to the shim for the next pipeline.
pub(crate) fn stage(plan: &TapPlan) {
    app_taps::set_tapped(plan.bundles());
    let objects: Vec<u32> = plan
        .apps
        .iter()
        .flat_map(|(_, ids)| ids.iter().copied())
        .collect();
    let lengths: Vec<u32> = plan.apps.iter().map(|(_, ids)| ids.len() as u32).collect();
    // SAFETY: `objects` and `lengths` are live Vecs for the call. The shim copies them into its
    // own arrays and checks `count` against its app-tap limit. `objects.len()` is the sum of
    // `lengths` by construction in this function, and the layout and mix callbacks are 'static fns.
    unsafe {
        nf_live_set_app_taps(
            objects.as_ptr(),
            lengths.as_ptr(),
            lengths.len() as u32,
            Some(app_taps::publish_layout),
            Some(mix_callback),
        )
    };
}
