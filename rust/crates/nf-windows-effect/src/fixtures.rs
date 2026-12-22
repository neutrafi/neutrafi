//! Test-only settings and signals shared by the unit tests.

use nf_correction::CorrectionSettings;
use nf_eq::{GlobalEq, GraphicEq, ParametricEq};
use nf_live::{LiveParams, DEFAULT_LIMITER_CEILING_DBFS, LIVE_PARAMS_VERSION};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};

/// A folder under the system temp dir, removed when dropped.
pub struct TempDir(PathBuf);

impl TempDir {
    pub fn new(name: &str) -> Self {
        static NEXT: AtomicU32 = AtomicU32::new(0);
        let unique = NEXT.fetch_add(1, Ordering::Relaxed);
        let path =
            std::env::temp_dir().join(format!("nf-effect-{name}-{}-{unique}", std::process::id()));
        let _ = std::fs::remove_dir_all(&path);
        std::fs::create_dir_all(&path).expect("temp dir");
        Self(path)
    }

    pub fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// Params that play no correction and no EQ except a preamp.
pub fn params(process: bool, preamp_db: f32) -> LiveParams {
    LiveParams {
        version: LIVE_PARAMS_VERSION,
        process,
        correction: CorrectionSettings::default(),
        night: None,
        channel_delay_ms: [0.0, 0.0],
        bypassed: false,
        compare: false,
        auto_headroom: false,
        target: Vec::new(),
        eq: GlobalEq {
            enabled: true,
            preamp_db,
            graphic: GraphicEq::default(),
            parametric: ParametricEq::default(),
        },
        compare_offset_db: 0.0,
        check: None,
        limiter_ceiling_dbfs: DEFAULT_LIMITER_CEILING_DBFS,
        route: nf_live::Route::default(),
    }
}

/// A mono sine, `frames` long.
pub fn sine(frames: usize, hz: f32, rate: u32, amplitude: f32) -> Vec<f32> {
    (0..frames)
        .map(|n| amplitude * (2.0 * std::f32::consts::PI * hz * n as f32 / rate as f32).sin())
        .collect()
}
