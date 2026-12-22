use super::{ConnectionState, RemoteServer};
use crate::rate::SlidingWindow;
use std::net::IpAddr;
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

impl RemoteServer {
    pub(crate) fn next_seq(&self) -> u64 {
        self.inner.seq.fetch_add(1, Ordering::SeqCst) + 1
    }

    pub(crate) fn next_message_id(&self) -> String {
        format!(
            "s-{}",
            self.inner.message_seq.fetch_add(1, Ordering::SeqCst) + 1
        )
    }

    pub(crate) fn device_revoked(&self, connection: &ConnectionState) -> bool {
        connection
            .device_id()
            .is_some_and(|id| !self.inner.devices.contains(id).unwrap_or(true))
    }

    pub(crate) fn take_session(&self, token: &str) -> Option<String> {
        let mut sessions = self.inner.sessions.lock().ok()?;
        let now = Instant::now();
        sessions.retain(|_, session| session.expires_at > now);
        sessions
            .remove(token)
            .filter(|session| session.expires_at > now)
            .map(|session| session.device_id)
    }

    pub(crate) fn allow_auth(&self, ip: IpAddr) -> Option<u64> {
        let mut windows = self.inner.auth_windows.lock().ok()?;
        let window = windows
            .entry(ip)
            .or_insert_with(|| SlidingWindow::new(5, Duration::from_secs(60)));
        if window.allow(Instant::now()) {
            None
        } else {
            Some(window.retry_after_ms())
        }
    }

    pub(crate) fn allow_hello(&self, ip: IpAddr) -> Option<u64> {
        let mut windows = self.inner.hello_windows.lock().ok()?;
        let window = windows
            .entry(ip)
            .or_insert_with(|| SlidingWindow::new(3, Duration::from_secs(60)));
        if window.allow(Instant::now()) {
            None
        } else {
            Some(window.retry_after_ms())
        }
    }

    /// A phone signed in, so its attempts were no guesses. Without this, a
    /// phone on a weak Wi-Fi is refused after three reconnects in a minute.
    pub(crate) fn forget_attempts(&self, ip: IpAddr) {
        for windows in [&self.inner.auth_windows, &self.inner.hello_windows] {
            if let Ok(mut windows) = windows.lock() {
                windows.remove(&ip);
            }
        }
    }

    pub(crate) fn survey_active(&self) -> bool {
        self.inner.survey_connections.load(Ordering::SeqCst) > 0
    }

    /// The pairing window closed without a new phone.
    pub(crate) fn pairing_closed(&self) {
        self.update_advertisement(false, self.survey_active());
        self.inner.backend.status_changed();
    }

    pub(crate) fn update_advertisement(&self, pairing_armed: bool, survey_active: bool) {
        if let Ok(mut advertisement) = self.inner.advertisement.lock() {
            if let Some(advertisement) = advertisement.as_mut() {
                let _ = advertisement.update(pairing_armed, survey_active);
            }
        }
    }
}
