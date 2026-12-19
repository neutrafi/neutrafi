use std::collections::VecDeque;

/// Settings for [`StillnessDetector`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct StillnessConfig {
    /// How long the ranges must hold steady, in seconds.
    pub window_s: f64,
    /// Largest spread (max − min) of one speaker's ranges inside the window, in metres.
    pub max_spread_m: f64,
    /// Fewest clicks at least one speaker needs inside the window.
    pub min_clicks: usize,
}

impl Default for StillnessConfig {
    fn default() -> Self {
        Self {
            window_s: 1.0,
            // Live click ranges jitter by about ±5 mm; the measure step rejects
            // a capture moved by more than 2 cm.
            max_spread_m: 0.02,
            min_clicks: 3,
        }
    }
}

/// Acoustic stillness from click timing only: the mic is
/// still when, over the last window, each speaker's click ranges stay within
/// a small spread. Positions and motion axes are not used.
#[derive(Clone, Debug, PartialEq)]
pub struct StillnessDetector {
    config: StillnessConfig,
    /// `(time_s, speaker, range_m)`, oldest first, within one window of the newest.
    clicks: VecDeque<(f64, usize, f64)>,
}

impl StillnessDetector {
    /// A detector with no clicks.
    pub fn new(config: StillnessConfig) -> Self {
        Self {
            config,
            clicks: VecDeque::new(),
        }
    }

    /// Add one click range from `speaker`, heard at `time_s`. Non-finite values
    /// and times before the newest click are ignored.
    pub fn add(&mut self, time_s: f64, speaker: usize, range_m: f64) {
        if !time_s.is_finite() || !range_m.is_finite() {
            return;
        }
        if self
            .clicks
            .back()
            .is_some_and(|(last, _, _)| time_s < *last)
        {
            return;
        }
        self.clicks.push_back((time_s, speaker, range_m));
        let oldest = time_s - self.config.window_s;
        while self
            .clicks
            .front()
            .is_some_and(|(time, _, _)| *time < oldest)
        {
            self.clicks.pop_front();
        }
    }

    /// Forget every click, after a stream gap or when tracking restarts.
    pub fn reset(&mut self) {
        self.clicks.clear();
    }

    /// Whether the mic has been still for the whole window ending at the newest click.
    pub fn is_still(&self) -> bool {
        let (Some(first), Some(last)) = (self.clicks.front(), self.clicks.back()) else {
            return false;
        };
        // The kept clicks must span most of the window, so a short burst can't pass.
        if last.0 - first.0 < 0.8 * self.config.window_s {
            return false;
        }
        let mut speakers: Vec<usize> = self.clicks.iter().map(|(_, speaker, _)| *speaker).collect();
        speakers.sort_unstable();
        speakers.dedup();
        let mut enough_clicks = false;
        for speaker in speakers {
            let (count, low, high) = self
                .clicks
                .iter()
                .filter(|(_, from, _)| *from == speaker)
                .fold(
                    (0_usize, f64::INFINITY, f64::NEG_INFINITY),
                    |(n, low, high), (_, _, range)| (n + 1, low.min(*range), high.max(*range)),
                );
            if high - low > self.config.max_spread_m {
                return false;
            }
            if count >= self.config.min_clicks {
                enough_clicks = true;
            }
        }
        enough_clicks
    }
}
