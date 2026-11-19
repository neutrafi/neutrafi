//! Resolve persisted bundle identifiers to live CoreAudio process objects.
//!
//! Exclusions are stored by bundle ID because PIDs and process object IDs
//! change on every launch. When the tap is built (and whenever the process
//! list changes) those bundle IDs are matched case-insensitively against the
//! process objects the HAL currently knows about. Matching is intentionally
//! pure so it can be tested with a fake process list and reused by the live
//! engine without a CoreAudio round-trip.

use crate::types::AudioProcess;
use std::collections::BTreeSet;

/// Status shown next to one saved exclusion.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ExclusionState {
    /// The bundle currently owns at least one process object in the tap list.
    Applied,
    /// The bundle is saved but no process object is alive right now.
    NotRunning,
    /// The host or OS cannot exclude processes from the tap.
    Unsupported,
}

impl ExclusionState {
    /// Stable code the Tauri layer sends to the UI.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Applied => "applied",
            Self::NotRunning => "not-running",
            Self::Unsupported => "unsupported",
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ExclusionResolution {
    /// Deduplicated process object IDs to pass to the tap description.
    pub objects: Vec<u32>,
    /// Lower-cased bundle IDs that currently have a process object.
    pub applied: BTreeSet<String>,
    /// Lower-cased saved bundle IDs with no matching process object.
    pub not_running: Vec<String>,
}

impl ExclusionResolution {
    pub fn state(&self, bundle_id: &str, supported: bool) -> ExclusionState {
        if !supported {
            return ExclusionState::Unsupported;
        }
        let key = normalize(bundle_id);
        if self.applied.contains(&key) {
            ExclusionState::Applied
        } else {
            ExclusionState::NotRunning
        }
    }
}

fn normalize(bundle_id: &str) -> String {
    bundle_id.trim().to_lowercase()
}

/// Match saved bundle IDs against the current process list.
pub fn resolve_exclusions(excluded: &[String], processes: &[AudioProcess]) -> ExclusionResolution {
    resolve_exclusion_objects(
        excluded,
        processes
            .iter()
            .map(|process| (process.bundle_id.clone(), process.object_id)),
    )
}

/// Match saved bundle IDs against `(bundle_id, object_id)` pairs.
///
/// Processes with no bundle ID or no HAL object ID are ignored: a tap cannot
/// address them. Duplicate bundle IDs (helper processes, multiple instances)
/// contribute every live process object, because excluding only one of them
/// would leave part of the app audible.
pub fn resolve_exclusion_objects<I>(excluded: &[String], processes: I) -> ExclusionResolution
where
    I: IntoIterator<Item = (String, u32)>,
{
    let mut resolution = ExclusionResolution::default();
    let wanted: BTreeSet<String> = excluded
        .iter()
        .map(|bundle| normalize(bundle))
        .filter(|bundle| !bundle.is_empty())
        .collect();

    for (bundle_id, object_id) in processes {
        let bundle = normalize(&bundle_id);
        if bundle.is_empty() || object_id == 0 || !wanted.contains(&bundle) {
            continue;
        }
        if !resolution.objects.contains(&object_id) {
            resolution.objects.push(object_id);
        }
        resolution.applied.insert(bundle);
    }

    resolution.not_running = excluded
        .iter()
        .map(|bundle| normalize(bundle))
        .filter(|bundle| !bundle.is_empty() && !resolution.applied.contains(bundle))
        .collect();
    resolution.not_running.sort();
    resolution.not_running.dedup();
    // Sort the process objects so two process-list reads with a different
    // enumeration order compare equal and do not trigger a pointless rebuild.
    resolution.objects.sort_unstable();
    resolution
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fake::{sample_process, sample_process_with_object};

    fn excluded(values: &[&str]) -> Vec<String> {
        values.iter().map(|value| value.to_string()).collect()
    }

    #[test]
    fn matches_case_insensitively_and_ignores_unrelated_processes() {
        let processes = vec![
            sample_process_with_object("com.cockos.reaper", "REAPER", 40, 12),
            sample_process("com.apple.Safari", "Safari", 41),
        ];
        let resolution = resolve_exclusions(&excluded(&["COM.Cockos.REAPER"]), &processes);
        assert_eq!(resolution.objects, vec![12]);
        assert_eq!(
            resolution.state("com.cockos.reaper", true),
            ExclusionState::Applied
        );
        assert!(resolution.not_running.is_empty());
    }

    #[test]
    fn every_instance_of_a_bundle_is_excluded_once() {
        let processes = vec![
            sample_process_with_object("com.ableton.live", "Live", 50, 21),
            sample_process_with_object("com.ableton.live", "Live", 51, 22),
            sample_process_with_object("com.ableton.live", "Live", 52, 21),
            sample_process_with_object("com.ableton.live", "Live", 53, 0),
        ];
        let resolution = resolve_exclusions(&excluded(&["com.ableton.live"]), &processes);
        assert_eq!(resolution.objects, vec![21, 22]);
    }

    #[test]
    fn a_saved_app_that_is_not_running_is_reported_not_running() {
        let processes = vec![sample_process_with_object(
            "com.apple.Safari",
            "Safari",
            41,
            7,
        )];
        let resolution = resolve_exclusions(&excluded(&["com.cockos.reaper"]), &processes);
        assert!(resolution.objects.is_empty());
        assert_eq!(
            resolution.state("com.cockos.reaper", true),
            ExclusionState::NotRunning
        );
        assert_eq!(resolution.not_running, vec!["com.cockos.reaper"]);
    }

    #[test]
    fn unsupported_capability_overrides_a_running_app() {
        let processes = vec![sample_process_with_object(
            "com.cockos.reaper",
            "REAPER",
            40,
            12,
        )];
        let resolution = resolve_exclusions(&excluded(&["com.cockos.reaper"]), &processes);
        assert_eq!(
            resolution.state("com.cockos.reaper", false),
            ExclusionState::Unsupported
        );
    }

    #[test]
    fn blank_and_duplicate_identifiers_are_normalised() {
        let processes = vec![sample_process_with_object(
            "com.cockos.reaper",
            "REAPER",
            40,
            12,
        )];
        let resolution = resolve_exclusions(
            &excluded(&["  ", "com.cockos.reaper", "com.cockos.reaper"]),
            &processes,
        );
        assert_eq!(resolution.objects, vec![12]);
        assert!(resolution.not_running.is_empty());
    }
}
