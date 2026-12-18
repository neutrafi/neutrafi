//! Output clip state for the tray and the UI.
//!
//! The live chain bumps a counter (one relaxed atomic add) for a block whose
//! pre-limiter signal reaches full scale while the chain input stays at or
//! below full scale, so an EQ or tone boost still shows Clipping but an app
//! boosted above 100 percent does not. A control-side thread polls it, holds
//! Clip for [`HOLD`] after the last counted block, and reports each change:
//! the tray re-renders and every window gets [`CLIP_EVENT`] with the new state.

use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};
use tauri::{AppHandle, Emitter};

/// Payload: `true` while Clip is latched, `false` once it falls back.
pub const CLIP_EVENT: &str = "audio://clip";
/// How long Clip stays on after the last clipped block.
const HOLD: Duration = Duration::from_secs(2);
/// Poll period; a clip shows within this time.
const POLL: Duration = Duration::from_millis(250);

static CLIPPED: AtomicBool = AtomicBool::new(false);

/// Whether Clip is latched right now.
pub fn clipped() -> bool {
    CLIPPED.load(Ordering::Relaxed)
}

/// Holds Clip for [`HOLD`] after the counter last moved. Pure, so tests drive
/// it with made-up instants.
#[derive(Debug, Default)]
pub struct ClipLatch {
    seen: u32,
    until: Option<Instant>,
}

impl ClipLatch {
    /// Start from the counter's current value so earlier clips do not count.
    pub fn new(count: u32) -> Self {
        Self {
            seen: count,
            until: None,
        }
    }

    /// Feed the counter at `now`; returns whether Clip is latched.
    pub fn update(&mut self, count: u32, now: Instant) -> bool {
        if count != self.seen {
            self.seen = count;
            self.until = Some(now + HOLD);
        }
        self.until.is_some_and(|until| now < until)
    }
}

/// Poll `counter` for the life of the app.
pub fn watch(app: AppHandle, counter: Arc<AtomicU32>) {
    let spawned = std::thread::Builder::new()
        .name("neutrafi-clip".to_string())
        .spawn(move || {
            let mut latch = ClipLatch::new(counter.load(Ordering::Relaxed));
            loop {
                std::thread::sleep(POLL);
                let now = latch.update(counter.load(Ordering::Relaxed), Instant::now());
                if CLIPPED.swap(now, Ordering::Relaxed) != now {
                    let _ = app.emit(CLIP_EVENT, now);
                    super::refresh(&app);
                }
            }
        });
    if let Err(error) = spawned {
        tracing::warn!("Neutrafi clip watch is unavailable: {error}");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clip_latches_for_two_seconds_after_the_last_clipped_block() {
        let start = Instant::now();
        let at = |ms: u64| start + Duration::from_millis(ms);
        let mut latch = ClipLatch::new(7);
        // Clips before the watch started do not count.
        assert!(!latch.update(7, at(0)));

        assert!(latch.update(8, at(100)));
        assert!(latch.update(8, at(2_099)));
        assert!(!latch.update(8, at(2_100)));

        // Each new clip extends the hold from that moment.
        assert!(latch.update(9, at(3_000)));
        assert!(latch.update(12, at(4_500)));
        assert!(latch.update(12, at(6_499)));
        assert!(!latch.update(12, at(6_500)));

        // A wrapped counter still reads as a change.
        let mut wrapped = ClipLatch::new(u32::MAX);
        assert!(wrapped.update(u32::MAX.wrapping_add(1), at(0)));
    }
}
