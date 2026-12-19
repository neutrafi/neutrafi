//! Token bucket and sliding window limits, with explicit instants.

use super::*;

#[test]
fn token_bucket_spends_its_burst_then_refills_at_the_rate() {
    let start = Instant::now();
    let mut bucket = TokenBucket::new(2.0, 3.0);
    assert!(bucket.allow(start));
    assert!(bucket.allow(start));
    assert!(bucket.allow(start));
    assert!(!bucket.allow(start), "burst of 3 is spent");
    assert_eq!(bucket.retry_after_ms(), 500, "one token at 2/s");
    assert!(!bucket.allow(start + Duration::from_millis(499)));
    assert!(bucket.allow(start + Duration::from_millis(500)));
}

#[test]
fn token_bucket_never_refills_past_capacity() {
    let start = Instant::now();
    let mut bucket = TokenBucket::new(10.0, 2.0);
    let later = start + Duration::from_secs(60);
    assert!(bucket.allow(later));
    assert!(bucket.allow(later));
    assert!(!bucket.allow(later), "capacity caps the refill");
    assert_eq!(bucket.retry_after_ms(), 100);
}

#[test]
fn token_bucket_ignores_a_clock_that_goes_backwards() {
    let start = Instant::now();
    let mut bucket = TokenBucket::new(1.0, 1.0);
    assert!(bucket.allow(start + Duration::from_secs(5)));
    assert!(!bucket.allow(start), "earlier instant adds no tokens");
}

#[test]
fn token_bucket_retry_is_zero_while_a_token_is_available() {
    let bucket = TokenBucket::new(1.0, 1.0);
    assert_eq!(bucket.retry_after_ms(), 0);
}

#[test]
fn sliding_window_rejects_at_the_limit_without_recording() {
    let start = Instant::now();
    let mut window = SlidingWindow::new(2, Duration::from_secs(10));
    assert!(window.allow(start));
    assert!(window.allow(start + Duration::from_secs(1)));
    assert!(!window.allow(start + Duration::from_secs(2)));
    assert!(!window.allow(start + Duration::from_secs(3)));
    assert!(
        window.allow(start + Duration::from_secs(10)),
        "first event expired"
    );
}

#[test]
fn sliding_window_expires_events_at_exactly_the_window_length() {
    let start = Instant::now();
    let mut window = SlidingWindow::new(1, Duration::from_secs(5));
    assert!(window.allow(start));
    assert!(!window.allow(start + Duration::from_millis(4_999)));
    assert!(window.allow(start + Duration::from_secs(5)));
}

#[test]
fn sliding_window_zero_limit_rejects_everything() {
    let mut window = SlidingWindow::new(0, Duration::from_secs(1));
    assert!(!window.allow(Instant::now()));
    assert_eq!(window.retry_after_ms(), 0, "nothing recorded to wait for");
}

#[test]
fn sliding_window_retry_after_is_bounded_by_the_window() {
    let mut window = SlidingWindow::new(1, Duration::from_secs(3_600));
    assert_eq!(window.retry_after_ms(), 0);
    assert!(window.allow(Instant::now()));
    let retry = window.retry_after_ms();
    assert!(retry > 0 && retry <= 3_600_000, "retry {retry}");
}
