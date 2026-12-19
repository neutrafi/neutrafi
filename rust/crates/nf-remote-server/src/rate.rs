//! Small rate limiters from the protocol's §11.2 table.

use std::collections::VecDeque;
use std::time::{Duration, Instant};

/// Token bucket: sustained rate plus a burst capacity.
#[derive(Debug, Clone)]
pub struct TokenBucket {
    rate_per_sec: f64,
    capacity: f64,
    tokens: f64,
    last: Instant,
}

impl TokenBucket {
    /// New full bucket.
    pub fn new(rate_per_sec: f64, capacity: f64) -> Self {
        Self {
            rate_per_sec,
            capacity,
            tokens: capacity,
            last: Instant::now(),
        }
    }

    /// Take one token if available.
    pub fn allow(&mut self, now: Instant) -> bool {
        let elapsed = now.saturating_duration_since(self.last).as_secs_f64();
        self.tokens = (self.tokens + elapsed * self.rate_per_sec).min(self.capacity);
        self.last = now;
        if self.tokens >= 1.0 {
            self.tokens -= 1.0;
            true
        } else {
            false
        }
    }

    /// Milliseconds until one token is available, for `details.retryAfterMs`.
    pub fn retry_after_ms(&self) -> u64 {
        if self.tokens >= 1.0 {
            0
        } else {
            (((1.0 - self.tokens) / self.rate_per_sec) * 1000.0).ceil() as u64
        }
    }
}

/// Sliding-window counter keyed only in memory.
#[derive(Debug, Clone)]
pub struct SlidingWindow {
    limit: usize,
    window: Duration,
    events: VecDeque<Instant>,
}

impl SlidingWindow {
    /// New empty window.
    pub fn new(limit: usize, window: Duration) -> Self {
        Self {
            limit,
            window,
            events: VecDeque::new(),
        }
    }

    /// Record and allow one event, or reject without recording.
    pub fn allow(&mut self, now: Instant) -> bool {
        while self
            .events
            .front()
            .is_some_and(|at| now.duration_since(*at) >= self.window)
        {
            self.events.pop_front();
        }
        if self.events.len() >= self.limit {
            return false;
        }
        self.events.push_back(now);
        true
    }

    /// Milliseconds until the oldest event leaves the window.
    pub fn retry_after_ms(&self) -> u64 {
        self.events
            .front()
            .map(|at| self.window.saturating_sub(at.elapsed()).as_millis().max(1) as u64)
            .unwrap_or(0)
    }
}

#[cfg(test)]
mod tests;
