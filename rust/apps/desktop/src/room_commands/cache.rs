//! Process-local analysis cache and the ids handed to the UI.

#[allow(clippy::wildcard_imports)]
use super::*;

#[derive(Clone)]
pub(super) struct CachedAnalysis {
    pub(super) sample_rate: u32,
    pub(super) samples: Vec<f64>,
    pub(super) right_samples: Option<Vec<f64>>,
    pub(super) summary: RoomAnalysis,
}

#[derive(Default)]
pub(super) struct AnalysisCache {
    order: VecDeque<String>,
    entries: std::collections::HashMap<String, CachedAnalysis>,
}

impl AnalysisCache {
    pub(super) fn insert(&mut self, cached: CachedAnalysis) {
        let id = cached.summary.analysis_id.clone();
        if self.entries.contains_key(&id) {
            self.order.retain(|existing| existing != &id);
        }
        self.entries.insert(id.clone(), cached);
        self.order.push_back(id);
        while self.order.len() > MAX_CACHED_ANALYSES {
            if let Some(oldest) = self.order.pop_front() {
                self.entries.remove(&oldest);
            }
        }
    }

    pub(super) fn get(&self, id: &str) -> Option<&CachedAnalysis> {
        self.entries.get(id)
    }
}

#[cfg(not(test))]
pub(super) fn cache() -> &'static Mutex<AnalysisCache> {
    static ANALYSIS_CACHE: std::sync::OnceLock<Mutex<AnalysisCache>> = std::sync::OnceLock::new();
    ANALYSIS_CACHE.get_or_init(Mutex::default)
}

/// Each test runs on its own thread. A cache per thread keeps tests that run
/// side by side from pushing out each other's analyses.
#[cfg(test)]
pub(super) fn cache() -> &'static Mutex<AnalysisCache> {
    thread_local!(static CACHE: &'static Mutex<AnalysisCache> = Box::leak(Box::default()));
    CACHE.with(|cache| *cache)
}

pub(super) fn lock_cache() -> Result<std::sync::MutexGuard<'static, AnalysisCache>, RoomCommandError>
{
    cache()
        .lock()
        .map_err(|_| RoomCommandError::internal("analysis cache lock poisoned"))
}

pub(super) fn next_id(prefix: &str) -> String {
    let sequence = NEXT_ID.fetch_add(1, Ordering::Relaxed);
    format!("{prefix}-{}-{sequence}", unix_seconds())
}
