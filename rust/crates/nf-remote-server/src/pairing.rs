//! Pairing windows: six-digit code plus a one-time QR token.
//!
//! Both credentials refer to one armed session and either may be used once.
//! Five wrong attempts invalidate the session, and a success burns it. Codes
//! and tokens are compared in constant time and never logged.

use crate::store::constant_time_eq;
use base64::Engine as _;
use std::collections::VecDeque;
use std::sync::Mutex;
use std::time::{Duration, Instant, SystemTime};

/// Token bytes generated for the QR credential (spec requires ≥ 32 bytes).
const TOKEN_BYTES: usize = 32;
/// Failed attempts that burn a session.
const MAX_ATTEMPTS: u8 = 5;
/// Rolling window for "new pairing sessions per desktop" (spec §11.2).
const NEW_SESSION_LIMIT: usize = 10;
const NEW_SESSION_WINDOW: Duration = Duration::from_secs(60 * 60);

/// An armed pairing session as shown by the desktop.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PairingTicket {
    /// Six decimal digits for manual entry.
    pub code: String,
    /// One-time base64url token embedded in the QR URI.
    pub token: String,
    /// Absolute expiry, Unix milliseconds.
    pub expires_at_ms: u64,
    /// Remaining lifetime in whole seconds.
    pub expires_in_sec: u64,
}

/// Why a credential was accepted or rejected.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum VerifyResult {
    /// Accepted; the session has been burned.
    Accepted,
    /// Wrong credential; the attempt was counted.
    Invalid,
    /// The window closed.
    Expired,
    /// No session is armed.
    Missing,
    /// Too many attempts; the session was invalidated.
    Burned,
}

#[derive(Debug)]
struct ActivePairing {
    code: String,
    token: String,
    expires_at: Instant,
    expires_at_ms: u64,
    attempts: u8,
}

/// Thread-safe pairing-session manager.
#[derive(Debug)]
pub struct PairingManager {
    window: Duration,
    active: Mutex<Option<ActivePairing>>,
    new_sessions: Mutex<VecDeque<Instant>>,
}

impl PairingManager {
    /// New manager with the protocol's 120 s window.
    pub fn new(window: Duration) -> Self {
        Self {
            window,
            active: Mutex::new(None),
            new_sessions: Mutex::new(VecDeque::new()),
        }
    }

    /// Arm a new session, invalidating any earlier code/token. Returns `None`
    /// when the desktop has created ten sessions in the last hour.
    pub fn arm(&self) -> Option<PairingTicket> {
        let now = Instant::now();
        {
            let mut sessions = self.new_sessions.lock().ok()?;
            while sessions
                .front()
                .is_some_and(|created| now.duration_since(*created) > NEW_SESSION_WINDOW)
            {
                sessions.pop_front();
            }
            if sessions.len() >= NEW_SESSION_LIMIT {
                return None;
            }
            sessions.push_back(now);
        }

        let code = generate_code()?;
        let token = generate_token()?;
        let expires_at = now + self.window;
        let expires_at_ms = unix_ms() + self.window.as_millis() as u64;
        let ticket = PairingTicket {
            code: code.clone(),
            token: token.clone(),
            expires_at_ms,
            expires_in_sec: self.window.as_secs(),
        };
        let mut active = self.active.lock().ok()?;
        *active = Some(ActivePairing {
            code,
            token,
            expires_at,
            expires_at_ms,
            attempts: 0,
        });
        Some(ticket)
    }

    /// Current ticket while the window is open, for status polling.
    pub fn current(&self) -> Option<PairingTicket> {
        let active = self.active.lock().ok()?;
        let session = active.as_ref()?;
        if Instant::now() >= session.expires_at {
            return None;
        }
        Some(PairingTicket {
            code: session.code.clone(),
            token: session.token.clone(),
            expires_at_ms: session.expires_at_ms,
            expires_in_sec: remaining_secs(session),
        })
    }

    /// Whether a session is currently armed and unexpired.
    pub fn is_armed(&self) -> bool {
        self.current().is_some()
    }

    /// Clear an expired session; true when one had expired since the last check.
    pub fn expire_if_due(&self) -> bool {
        let Ok(mut active) = self.active.lock() else {
            return false;
        };
        let expired = active
            .as_ref()
            .is_some_and(|session| Instant::now() >= session.expires_at);
        if expired {
            *active = None;
        }
        expired
    }

    /// Verify a six-digit manual code.
    pub fn verify_code(&self, code: &str) -> VerifyResult {
        self.verify(|session| constant_time_eq(session.code.as_bytes(), code.as_bytes()))
    }

    /// Verify the one-time QR token.
    pub fn verify_token(&self, token: &str) -> VerifyResult {
        self.verify(|session| constant_time_eq(session.token.as_bytes(), token.as_bytes()))
    }

    /// Close the window explicitly (pairing succeeded or was cancelled).
    pub fn burn(&self) {
        if let Ok(mut active) = self.active.lock() {
            *active = None;
        }
    }

    /// Close the window only when it still contains `token`/`code`.
    pub fn burn_if_matches(&self, token: Option<&str>, code: Option<&str>) {
        let Ok(mut active) = self.active.lock() else {
            return;
        };
        let matches = active.as_ref().is_some_and(|session| {
            token
                .map(|value| constant_time_eq(session.token.as_bytes(), value.as_bytes()))
                .unwrap_or(false)
                || code
                    .map(|value| constant_time_eq(session.code.as_bytes(), value.as_bytes()))
                    .unwrap_or(false)
        });
        if matches {
            *active = None;
        }
    }

    fn verify(&self, matches: impl FnOnce(&ActivePairing) -> bool) -> VerifyResult {
        let Ok(mut active) = self.active.lock() else {
            return VerifyResult::Missing;
        };
        let Some(session) = active.as_mut() else {
            return VerifyResult::Missing;
        };
        if Instant::now() >= session.expires_at {
            *active = None;
            return VerifyResult::Expired;
        }
        if matches(session) {
            *active = None;
            return VerifyResult::Accepted;
        }
        session.attempts = session.attempts.saturating_add(1);
        if session.attempts >= MAX_ATTEMPTS {
            *active = None;
            VerifyResult::Burned
        } else {
            VerifyResult::Invalid
        }
    }
}

fn remaining_secs(session: &ActivePairing) -> u64 {
    session
        .expires_at
        .saturating_duration_since(Instant::now())
        .as_secs()
}

fn generate_code() -> Option<String> {
    // Rejection-sample a 20-bit value so the distribution is uniform.
    loop {
        let mut bytes = [0_u8; 4];
        if getrandom::fill(&mut bytes).is_err() {
            // Fail closed: a predictable code is worse than no pairing window.
            return None;
        }
        let value = u32::from_le_bytes(bytes) & 0x000f_ffff;
        if value < 1_000_000 {
            return Some(format!("{value:06}"));
        }
    }
}

fn generate_token() -> Option<String> {
    let mut bytes = [0_u8; TOKEN_BYTES];
    if getrandom::fill(&mut bytes).is_err() {
        return None;
    }
    Some(base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(bytes))
}

fn unix_ms() -> u64 {
    SystemTime::now()
        .duration_since(SystemTime::UNIX_EPOCH)
        .map(|duration| duration.as_millis() as u64)
        .unwrap_or(0)
}
