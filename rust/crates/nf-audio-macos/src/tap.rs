//! The pure part of building a `CATapDescription`: normalise the excluded
//! process objects before they cross the Objective-C boundary.
//!
//! `CATapDescription` takes HAL process object IDs, not PIDs and not bundle
//! IDs. The normalisation here keeps the list deterministic (sorted, unique,
//! no zero placeholders) so a rebuild only happens when the effective set
//! actually changes.

use std::collections::BTreeSet;

/// Defensive upper bound. A machine with more than this many audio processes
/// is anomalous; truncating is better than passing a huge array to CoreAudio.
pub const MAX_EXCLUDED_PROCESSES: usize = 1024;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TapDescriptionSpec {
    excluded_processes: Vec<u32>,
}

impl TapDescriptionSpec {
    /// A global stereo tap that omits every listed process object.
    pub fn global_excluding<I>(processes: I) -> Self
    where
        I: IntoIterator<Item = u32>,
    {
        let mut unique: BTreeSet<u32> = processes.into_iter().filter(|id| *id != 0).collect();
        let mut excluded = Vec::with_capacity(unique.len().min(MAX_EXCLUDED_PROCESSES));
        while excluded.len() < MAX_EXCLUDED_PROCESSES {
            let Some(next) = unique.pop_first() else {
                break;
            };
            excluded.push(next);
        }
        Self {
            excluded_processes: excluded,
        }
    }

    pub fn excluded_processes(&self) -> &[u32] {
        &self.excluded_processes
    }

    /// True when this tap differs from the default "tap everything" tap.
    pub fn excludes_any(&self) -> bool {
        !self.excluded_processes.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn deduplicates_and_sorts_process_objects() {
        let spec = TapDescriptionSpec::global_excluding([9, 3, 9, 0, 4, 3]);
        assert_eq!(spec.excluded_processes(), &[3, 4, 9]);
        assert!(spec.excludes_any());
    }

    #[test]
    fn an_empty_list_is_the_default_global_tap() {
        let spec = TapDescriptionSpec::global_excluding([]);
        assert!(!spec.excludes_any());
        assert!(spec.excluded_processes().is_empty());
    }

    #[test]
    fn zero_is_not_a_process_object() {
        let spec = TapDescriptionSpec::global_excluding([0, 0]);
        assert!(!spec.excludes_any());
    }

    #[test]
    fn the_list_is_bounded() {
        let spec = TapDescriptionSpec::global_excluding(0..(MAX_EXCLUDED_PROCESSES as u32 + 50));
        assert_eq!(spec.excluded_processes().len(), MAX_EXCLUDED_PROCESSES);
        assert_eq!(spec.excluded_processes()[0], 1);
    }
}
