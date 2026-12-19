use super::*;
use crate::room_commands::cache::{AnalysisCache, CachedAnalysis};

fn entry(base: &RoomAnalysis, id: &str) -> CachedAnalysis {
    let mut summary = base.clone();
    summary.analysis_id = id.to_string();
    CachedAnalysis {
        sample_rate: DEFAULT_SAMPLE_RATE,
        samples: Vec::new(),
        right_samples: None,
        summary,
    }
}

#[test]
fn re_inserting_an_id_refreshes_its_place_before_eviction() {
    let base = simulated();
    let mut cache = AnalysisCache::default();
    cache.insert(entry(&base, "first"));
    cache.insert(entry(&base, "second"));
    cache.insert(entry(&base, "first"));
    for index in 0..crate::room_commands::MAX_CACHED_ANALYSES - 2 {
        cache.insert(entry(&base, &format!("fill-{index}")));
    }
    // "second" is now the oldest: one more insert evicts it, not "first".
    cache.insert(entry(&base, "newest"));
    assert!(cache.get("second").is_none());
    assert_eq!(
        cache.get("first").map(|c| c.summary.analysis_id.as_str()),
        Some("first")
    );
    assert!(cache.get("newest").is_some());
    assert!(cache.get("fill-0").is_some());
}

#[test]
fn the_cache_keeps_only_the_newest_analyses_up_to_its_limit() {
    let base = simulated();
    let mut cache = AnalysisCache::default();
    let total = crate::room_commands::MAX_CACHED_ANALYSES + 3;
    for index in 0..total {
        cache.insert(entry(&base, &format!("a-{index}")));
    }
    for index in 0..3 {
        assert!(
            cache.get(&format!("a-{index}")).is_none(),
            "a-{index} evicted"
        );
    }
    assert!(cache.get("a-3").is_some());
    assert!(cache.get(&format!("a-{}", total - 1)).is_some());
}
