//! Live registry of authenticated phone connections.
//!
//! A connection is counted from the moment its `auth` succeeds until its
//! [`LiveGuard`] is dropped. The guard lives in the connection's state, so it
//! is released on a clean close, on a dropped socket, on an idle timeout and
//! when the connection task is cancelled during shutdown. Unauthenticated
//! sockets never reach the registry.

use std::collections::HashMap;
use std::net::IpAddr;
use std::sync::{Arc, Mutex, MutexGuard};
use tokio::sync::Notify;

/// Open sockets one address may have. A phone uses one, and a few more while
/// it reconnects.
const MAX_SOCKETS_PER_ADDRESS: usize = 16;
/// Open sockets in total.
const MAX_SOCKETS: usize = 64;

/// Open sockets per peer address, signed in or not.
#[derive(Debug, Default)]
pub(crate) struct OpenSockets(Mutex<HashMap<IpAddr, usize>>);

impl OpenSockets {
    fn counts(&self) -> MutexGuard<'_, HashMap<IpAddr, usize>> {
        self.0
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    /// Count one more socket from `address`, or refuse it. It counts until the
    /// guard is dropped.
    pub(crate) fn open(self: &Arc<Self>, address: IpAddr) -> Option<SocketGuard> {
        let mut counts = self.counts();
        if counts.values().sum::<usize>() >= MAX_SOCKETS
            || counts.get(&address).copied().unwrap_or(0) >= MAX_SOCKETS_PER_ADDRESS
        {
            return None;
        }
        *counts.entry(address).or_insert(0) += 1;
        Some(SocketGuard {
            sockets: Arc::clone(self),
            address,
        })
    }
}

/// Keeps one socket counted until it is dropped.
#[derive(Debug)]
pub(crate) struct SocketGuard {
    sockets: Arc<OpenSockets>,
    address: IpAddr,
}

impl Drop for SocketGuard {
    fn drop(&mut self) {
        let mut counts = self.sockets.counts();
        if let Some(count) = counts.get_mut(&self.address) {
            *count -= 1;
            if *count == 0 {
                counts.remove(&self.address);
            }
        }
    }
}

/// Authenticated connections right now, keyed by paired device id.
#[derive(Default)]
pub(crate) struct LiveConnections {
    /// For each device, what wakes each of its connections to close.
    open: Mutex<HashMap<String, Vec<Arc<Notify>>>>,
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
            open: Mutex::new(HashMap::new()),
            on_change,
        }
    }

    fn notify(&self) {
        if let Some(on_change) = &self.on_change {
            on_change();
        }
    }

    fn open(&self) -> MutexGuard<'_, HashMap<String, Vec<Arc<Notify>>>> {
        // A panic while holding the lock must not leak connections forever.
        self.open
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    /// Count a connection. A phone uses one, so its older ones are dead or
    /// forgotten: they are told to close.
    fn connect(&self, device_id: &str, replaced: &Arc<Notify>) {
        {
            let mut open = self.open();
            let connections = open.entry(device_id.to_string()).or_default();
            for older in connections.iter() {
                older.notify_one();
            }
            connections.push(Arc::clone(replaced));
        }
        self.notify();
    }

    fn disconnect(&self, device_id: &str, replaced: &Arc<Notify>) {
        {
            let mut open = self.open();
            let Some(connections) = open.get_mut(device_id) else {
                return;
            };
            connections.retain(|other| !Arc::ptr_eq(other, replaced));
            if connections.is_empty() {
                open.remove(device_id);
            }
        }
        self.notify();
    }

    pub(crate) fn snapshot(&self) -> LiveSnapshot {
        let open = self.open();
        let mut device_ids: Vec<String> = open.keys().cloned().collect();
        device_ids.sort();
        LiveSnapshot {
            connections: open.values().map(Vec::len).sum(),
            device_ids,
        }
    }
}

/// Keeps one authenticated connection in the registry until it is dropped.
#[derive(Debug)]
pub(crate) struct LiveGuard {
    registry: Arc<LiveConnections>,
    device_id: String,
    replaced: Arc<Notify>,
}

impl LiveGuard {
    /// `replaced` is woken when the device signs in on another connection.
    pub(crate) fn new(
        registry: &Arc<LiveConnections>,
        device_id: &str,
        replaced: &Arc<Notify>,
    ) -> Self {
        registry.connect(device_id, replaced);
        Self {
            registry: registry.clone(),
            device_id: device_id.to_string(),
            replaced: replaced.clone(),
        }
    }
}

impl Drop for LiveGuard {
    fn drop(&mut self) {
        self.registry.disconnect(&self.device_id, &self.replaced);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn guard_counts_connections_per_device_and_releases_on_drop() {
        let registry = Arc::new(LiveConnections::default());
        assert_eq!(registry.snapshot(), LiveSnapshot::default());

        let first = LiveGuard::new(&registry, "dev_b", &Arc::default());
        let second = LiveGuard::new(&registry, "dev_a", &Arc::default());
        let third = LiveGuard::new(&registry, "dev_a", &Arc::default());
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
        registry.disconnect("ghost", &Arc::default());
        assert_eq!(registry.snapshot(), LiveSnapshot::default());
    }
}
