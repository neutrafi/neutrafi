//! Live registry of authenticated phone connections.
//!
//! A connection is counted from the moment its `auth` succeeds until its
//! [`LiveGuard`] is dropped. The guard lives in the connection's state, so it
//! is released on a clean close, on a dropped socket, on an idle timeout and
//! when the connection task is cancelled during shutdown. Unauthenticated
//! sockets never reach the registry.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, MutexGuard};

/// Authenticated connections right now, keyed by paired device id.
#[derive(Default)]
pub(crate) struct LiveConnections {
    counts: Mutex<HashMap<String, usize>>,
    on_change: Option<Arc<dyn Fn() + Send + Sync>>,
}

impl std::fmt::Debug for LiveConnections {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("LiveConnections")
            .field("snapshot", &self.snapshot())
            .finish_non_exhaustive()
    }
}

/// A point-in-time view of the registry.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct LiveSnapshot {
    /// Authenticated connections, counting each socket separately.
    pub connections: usize,
    /// Distinct paired device ids with at least one live connection, sorted.
    pub device_ids: Vec<String>,
}

impl LiveSnapshot {
    /// Whether the paired device has at least one authenticated connection.
    pub fn is_connected(&self, device_id: &str) -> bool {
        self.device_ids.iter().any(|id| id == device_id)
    }
}

impl LiveConnections {
    pub(crate) fn new(on_change: Option<Arc<dyn Fn() + Send + Sync>>) -> Self {
        Self {
            counts: Mutex::new(HashMap::new()),
            on_change,
        }
    }

    fn notify(&self) {
        if let Some(on_change) = &self.on_change {
            on_change();
        }
    }

    fn counts(&self) -> MutexGuard<'_, HashMap<String, usize>> {
        // A panic while holding the lock must not leak counts forever.
        self.counts
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    fn connect(&self, device_id: &str) {
        {
            *self.counts().entry(device_id.to_string()).or_insert(0) += 1;
        }
        self.notify();
    }

    fn disconnect(&self, device_id: &str) {
        let changed = {
            let mut counts = self.counts();
            match counts.get_mut(device_id) {
                Some(count) => {
                    *count = count.saturating_sub(1);
                    if *count == 0 {
                        counts.remove(device_id);
                    }
                    true
                }
                None => false,
            }
        };
        if changed {
            self.notify();
        }
    }

    pub(crate) fn snapshot(&self) -> LiveSnapshot {
        let counts = self.counts();
        let mut device_ids: Vec<String> = counts.keys().cloned().collect();
        device_ids.sort();
        LiveSnapshot {
            connections: counts.values().sum(),
            device_ids,
        }
    }
}

/// Keeps one authenticated connection in the registry until it is dropped.
#[derive(Debug)]
pub(crate) struct LiveGuard {
    registry: Arc<LiveConnections>,
    device_id: String,
}

impl LiveGuard {
    pub(crate) fn new(registry: &Arc<LiveConnections>, device_id: &str) -> Self {
        registry.connect(device_id);
        Self {
            registry: registry.clone(),
            device_id: device_id.to_string(),
        }
    }
}

impl Drop for LiveGuard {
    fn drop(&mut self) {
        self.registry.disconnect(&self.device_id);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn guard_counts_connections_per_device_and_releases_on_drop() {
        let registry = Arc::new(LiveConnections::default());
        assert_eq!(registry.snapshot(), LiveSnapshot::default());

        let first = LiveGuard::new(&registry, "dev_b");
        let second = LiveGuard::new(&registry, "dev_a");
        let third = LiveGuard::new(&registry, "dev_a");
        let snapshot = registry.snapshot();
        assert_eq!(snapshot.connections, 3);
        assert_eq!(
            snapshot.device_ids,
            vec!["dev_a".to_string(), "dev_b".to_string()]
        );
        assert!(snapshot.is_connected("dev_a"));

        drop(second);
        let snapshot = registry.snapshot();
        assert_eq!(snapshot.connections, 2);
        assert!(
            snapshot.is_connected("dev_a"),
            "one socket of dev_a is still open"
        );

        drop(third);
        let snapshot = registry.snapshot();
        assert_eq!(snapshot.connections, 1);
        assert!(!snapshot.is_connected("dev_a"));
        assert!(snapshot.is_connected("dev_b"));

        drop(first);
        assert_eq!(registry.snapshot(), LiveSnapshot::default());
    }

    #[test]
    fn disconnect_without_connect_never_underflows() {
        let registry = LiveConnections::default();
        registry.disconnect("ghost");
        assert_eq!(registry.snapshot(), LiveSnapshot::default());
    }
}
