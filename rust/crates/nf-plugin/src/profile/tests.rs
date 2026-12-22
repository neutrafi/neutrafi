mod channel;
mod discovery;
mod graphic;
mod load;
mod load_limits;
mod misc;
mod republish;
mod runtime;
mod runtime_errors;
mod selection;
mod stored;
mod worker;
mod worker_commands;

use std::fs;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

use crate::test_support::*;
use nf_test_support::env_cases;
use proptest::prelude::*;

use nf_eq::{Channel, FilterKind, ParametricBand};
use nf_profile::{
    Correction, HeadphoneCorrectionKind, LatencyMode, OutputBinding, ProfileEq, Safety, TargetRef,
};
use nf_target::TargetPreset;
use serde_json::json;

use super::*;
use crate::target::TargetMode;

struct TempDir {
    path: PathBuf,
}

impl TempDir {
    fn new() -> Self {
        static COUNTER: AtomicU64 = AtomicU64::new(0);
        let unique = format!(
            "nf-plugin-profile-{}-{}",
            std::process::id(),
            COUNTER.fetch_add(1, Ordering::Relaxed)
        );
        let path = std::env::temp_dir().join(unique);
        fs::create_dir_all(&path).expect("create temp dir");
        Self { path }
    }

    fn path(&self) -> &Path {
        &self.path
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.path);
    }
}

fn profile(id: &str, name: &str) -> Profile {
    Profile {
        schema_version: nf_profile::SCHEMA_VERSION,
        kind: nf_profile::PROFILE_KIND.to_string(),
        id: id.to_string(),
        name: name.to_string(),
        output: OutputBinding::portable(48_000),
        correction: Correction::None,
        eq: ProfileEq {
            target: TargetRef::with_params(
                TargetPreset::Preference,
                TargetPreset::Preference.params(),
            ),
            user_eq: GlobalEq::default(),
        },
        safety: Safety {
            headroom_db: 3.0,
            ..Safety::default()
        },
        latency_mode: LatencyMode::ZeroLatency,
        provenance: Vec::new(),
        extra: Default::default(),
    }
}

fn write_profile(dir: &Path, profile: &Profile) {
    profile
        .save(dir.join(format!("{}.json", profile.id)))
        .expect("save profile");
}

fn write_active(dir: &Path, id: &str) {
    fs::write(dir.join(ACTIVE_FILE), format!("{{\"id\":\"{id}\"}}\n")).expect("write active");
}

fn parametric_band() -> ParametricBand {
    ParametricBand {
        enabled: true,
        kind: FilterKind::Peaking,
        frequency_hz: 1_000.0,
        gain_db: -3.0,
        q: 1.0,
        channel: Channel::Both,
    }
}

/// A representative graphic (GraphicEQ-style) headphone curve with a steep
/// low end, a presence bump and a treble roll-off.
fn representative_graphic_profile(id: &str) -> Profile {
    let mut selected = profile(id, "Graphic parity");
    selected.correction = Correction::Headphone(nf_profile::HeadphoneCorrection {
        model_name: "Parity".to_string(),
        source: "parity.txt".to_string(),
        file_sha256: "b".repeat(64),
        kind: HeadphoneCorrectionKind::Graphic,
        bands: Vec::new(),
        points: [
            (20.0, -6.0),
            (50.0, -4.0),
            (100.0, -2.0),
            (200.0, 0.0),
            (500.0, 1.0),
            (1_000.0, 0.0),
            (2_000.0, -1.0),
            (4_000.0, -2.0),
            (8_000.0, -3.0),
            (16_000.0, -4.0),
            (20_000.0, -5.0),
        ]
        .into_iter()
        .map(|(hz, db)| nf_profile::ResponsePoint { hz, db })
        .collect(),
        preamp_db: -1.5,
    });
    // Correction only: the target and user EQ are a separate stage. The
    // desktop side has no EQ stage, so the safety headroom that the EQ
    // stage would attenuate by is zero too.
    selected.eq.target = TargetRef::from_preset(TargetPreset::Flat);
    selected.eq.target.shape = Some(nf_target::TargetShape { ear_gain_db: 0.0 });
    selected.safety.headroom_db = 0.0;
    selected
}

/// The pre-split composition, kept verbatim as a test oracle. It merged
/// the headphone correction into the same `nf-eq` document as the target
/// and user EQ and used one shared preamp.
fn legacy_compose_profile_eq(profile: &Profile, target: Option<&TargetRef>) -> GlobalEq {
    let mut eq = GlobalEq::default();
    let mut preamp_db = 0.0_f64;
    if let Correction::Headphone(headphone) = &profile.correction {
        preamp_db += f64::from(headphone.preamp_db);
        match headphone.kind {
            HeadphoneCorrectionKind::Parametric => {
                eq.parametric.bands.extend(headphone.bands.iter().cloned());
            }
            HeadphoneCorrectionKind::Graphic | HeadphoneCorrectionKind::Response => {
                for (index, frequency_hz) in GRAPHIC_FREQUENCIES_HZ.iter().enumerate() {
                    if let Some(response_db) = headphone.point_response_db(*frequency_hz) {
                        eq.graphic.bands_db[index] += response_db;
                    }
                }
            }
        }
    }
    if let Some(target) = target {
        apply_target_to_eq(&mut eq, target);
    }
    if profile.eq.user_eq.enabled {
        preamp_db += f64::from(profile.eq.user_eq.preamp_db);
        if profile.eq.user_eq.graphic.enabled {
            for (slot, source) in eq
                .graphic
                .bands_db
                .iter_mut()
                .zip(profile.eq.user_eq.graphic.bands_db.iter())
            {
                *slot += source;
            }
        }
        if profile.eq.user_eq.parametric.enabled {
            eq.parametric
                .bands
                .extend(profile.eq.user_eq.parametric.bands.iter().cloned());
        }
    }
    preamp_db -= f64::from(profile.safety.headroom_db);
    finalize_eq(eq, preamp_db, Vec::new())
        .expect("the legacy oracle composes")
        .0
}

fn valid_selection_json() -> String {
    serde_json::to_string(&ProfileSelection {
        mode: ProfileMode::Fixed,
        profile_id: Some("prf_studio".to_string()),
    })
    .expect("selection JSON")
}
