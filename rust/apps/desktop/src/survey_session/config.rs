//! Survey defaults, the position map and the clip and peak thresholds.

#[allow(clippy::wildcard_imports)]
use super::*;

/// Default number of survey positions (the product "Standard 9" budget).
pub const DEFAULT_POINT_COUNT: usize = 9;
/// Largest position list the UI offers.
pub const MAX_POINT_COUNT: usize = 15;
/// Smallest useful survey (the product requires at least three points).
pub const MIN_POINT_COUNT: usize = 3;
/// Capture chunk size requested from the phone.
pub const CAPTURE_MAX_CHUNK_BYTES: u32 = 65_536;
/// The default sweep settings.
pub const DEFAULT_SWEEP_START_HZ: f64 = 20.0;
/// The default sweep settings.
pub const DEFAULT_SWEEP_END_HZ: f64 = 20_000.0;
/// The default sweep settings.
pub const DEFAULT_SWEEP_DURATION_S: f64 = 4.0;
/// The default sweep settings.
pub const DEFAULT_SWEEP_FADE_S: f64 = 0.01;
/// Extra recording time after the sweep for the room tail.
pub const DEFAULT_CAPTURE_TAIL_MS: u32 = 1_000;
/// Recording margin that covers the round trip between "phone ready" and the
/// desktop actually starting playback. The desktop locates the sweep by peak
/// picking, so this only has to be generous, not exact.
pub const DEFAULT_SYNC_MARGIN_MS: u32 = 2_000;
/// Extra recording for the timing marks around the sweep: the first mark's
/// lead, the gap before the second mark and the mark itself.
pub const TIMING_MARKS_MS: u32 = 2_520;

pub(super) static NEXT_SURVEY: AtomicU64 = AtomicU64::new(1);

/// Raw phone samples at or above this count as clipped, as for a wired mic.
pub(super) const CLIP_LEVEL: f32 = 0.99;
/// A recording that never rises above this is too quiet, as for a wired mic.
pub(super) const MIN_PEAK_DBFS: f64 = -60.0;

/// Width and height of the phone's schematic room map, in map metres (§8.1).
pub const MAP_SIZE_M: [f64; 2] = [6.0, 4.0];
/// Left and right speakers on the phone's map, in map metres.
pub const MAP_SPEAKERS_M: [[f64; 2]; 2] = [[1.1, 0.7], [4.9, 0.7]];
/// The listening seat on the phone's map, in map metres.
pub const MAP_SEAT_M: [f64; 2] = [3.0, 2.9];
