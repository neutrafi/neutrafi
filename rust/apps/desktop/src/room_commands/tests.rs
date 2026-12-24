use super::*;

mod cache_eviction;
mod captures;
mod captures_edges;
mod captures_mic;
mod catalog_import;
mod channel_design;
mod copies;
mod design;
mod design_edges;
mod design_input;
mod encoding;
mod export;
mod import;
mod mic_edges;
mod nulls;
mod persist_files;
mod redesign_import;
mod restore;
mod rew_grid;
mod save_errors;
mod saving;
mod spectrum;

struct TempDir {
    path: PathBuf,
}

impl TempDir {
    fn new() -> Self {
        let unique = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("clock after epoch")
            .as_nanos();
        static COUNTER: AtomicU64 = AtomicU64::new(0);
        let sequence = COUNTER.fetch_add(1, Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!(
            "nf-room-commands-{}-{unique}-{sequence}",
            std::process::id()
        ));
        fs::create_dir_all(&path).expect("temp dir");
        Self { path }
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.path);
    }
}

fn simulated() -> RoomAnalysis {
    simulate_analysis("medium-room").expect("simulate")
}

fn design_for(analysis: &RoomAnalysis) -> RoomDesignResult {
    design_blocking(
        Some(analysis.analysis_id.clone()),
        None,
        TargetParams {
            bass_db: 3.0,
            tilt_db_at_20k: -3.0,
            treble_db: 0.0,
        },
        None,
        false,
        None,
        None,
    )
    .expect("design")
}

fn base64_encode(bytes: &[u8]) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut output = String::new();
    for chunk in bytes.chunks(3) {
        let first = chunk[0];
        let second = chunk.get(1).copied().unwrap_or(0);
        let third = chunk.get(2).copied().unwrap_or(0);
        output.push(TABLE[(first >> 2) as usize] as char);
        output.push(TABLE[(((first & 0b11) << 4) | (second >> 4)) as usize] as char);
        if chunk.len() > 1 {
            output.push(TABLE[(((second & 0b1111) << 2) | (third >> 6)) as usize] as char);
        } else {
            output.push('=');
        }
        if chunk.len() > 2 {
            output.push(TABLE[(third & 0b111111) as usize] as char);
        } else {
            output.push('=');
        }
    }
    output
}

fn save_request(name: &str, profile_id: Option<&str>) -> SaveRequest {
    let analysis = simulated();
    let design = design_for(&analysis);
    SaveRequest {
        name: name.to_string(),
        analysis,
        design,
        mic: None,
        captures: Vec::new(),
        profile_id: profile_id.map(str::to_string),
        activate: true,
        allow_missing_ir: false,
        saved_targets: Vec::new(),
    }
}

fn synthetic_ir(offset: f64, gain: f64) -> Vec<f64> {
    let room = ShoeboxRoom::with_rt60(
        ShoeboxDimensions::new(5.0, 4.0, 3.0),
        0.35,
        Vec3::new(1.4, 1.2, 1.1),
        Vec3::new(3.0 + offset, 2.2 + offset, 1.3),
        DEFAULT_SAMPLE_RATE,
    )
    .expect("room");
    room.simulate()
        .expect("impulse")
        .into_iter()
        .map(|sample| sample * gain)
        .collect()
}

fn insert_capture(
    store: &CaptureStore,
    survey: &str,
    point: &str,
    label: &str,
    channel: CaptureChannel,
    offset: f64,
    gain: f64,
) -> String {
    store
        .insert(crate::capture_store::NewCapture {
            survey_id: survey.to_string(),
            point_id: point.to_string(),
            label: label.to_string(),
            channel,
            sample_rate: DEFAULT_SAMPLE_RATE,
            samples: synthetic_ir(offset, gain),
            // A loopback cable was plugged in; the mic moves with `offset`.
            arrival_ms: Some(5.0 + 5.0 * offset),
            clipped: false,
            drift_ppm: Some(1.5),
            drift_warning: None,
        })
        .expect("insert capture")
        .handle
}

/// Three positions measured left and right; the right channel is 6 dB
/// quieter so the level-match report has a real value.
fn survey_store() -> (CaptureStore, Vec<String>) {
    let store = CaptureStore::new();
    let mut handles = Vec::new();
    for (index, offset) in [0.0, 0.25, -0.2].into_iter().enumerate() {
        let point = format!("p{index}");
        let label = format!("Point {}", index + 1);
        handles.push(insert_capture(
            &store,
            "survey-a",
            &point,
            &label,
            CaptureChannel::Left,
            offset,
            1.0,
        ));
        handles.push(insert_capture(
            &store,
            "survey-a",
            &point,
            &label,
            CaptureChannel::Right,
            offset + 0.08,
            0.5,
        ));
    }
    (store, handles)
}

/// One impulse-response capture shaped like the phone transfer tests need:
/// 8192 samples, `1.0` at index 200, 48 kHz.
fn insert_impulse_capture(
    store: &CaptureStore,
    survey: &str,
    point: &str,
    label: &str,
    channel: CaptureChannel,
) -> String {
    let mut samples = vec![0.0; 8192];
    samples[200] = 1.0;
    store
        .insert(crate::capture_store::NewCapture {
            survey_id: survey.to_string(),
            point_id: point.to_string(),
            label: label.to_string(),
            channel,
            sample_rate: 48_000,
            samples,
            arrival_ms: None,
            clipped: false,
            drift_ppm: Some(1.5),
            drift_warning: None,
        })
        .expect("insert capture")
        .handle
}

fn sloped_points(slope_db_per_oct: f64) -> Vec<RoomPoint> {
    (0..96)
        .map(|index| {
            let hz = 20.0 * 1_000f64.powf(index as f64 / 95.0);
            RoomPoint {
                hz,
                db: slope_db_per_oct * (hz / 1_000.0).log2(),
            }
        })
        .collect()
}

fn saved_simulated_room(temp: &TempDir, store: &ProfileStore) -> RoomSaveResult {
    let analysis = simulated();
    let design = design_for(&analysis);
    save_room_profile_blocking(
        temp.path.clone(),
        store.clone(),
        SaveRequest {
            name: "Living room".to_string(),
            analysis,
            design,
            mic: None,
            captures: Vec::new(),
            profile_id: None,
            activate: true,
            allow_missing_ir: false,
            saved_targets: Vec::new(),
        },
    )
    .expect("save")
}

fn mode_at_80_hz() -> Vec<RoomPoint> {
    (0..96)
        .map(|index| {
            let hz = 20.0 * 1_000f64.powf(index as f64 / 95.0);
            let octaves = (hz / 80.0).log2();
            RoomPoint {
                hz,
                db: 8.0 * (-(octaves * octaves) / (2.0 * 0.3 * 0.3)).exp(),
            }
        })
        .collect()
}

fn correction_near(design: &RoomDesignResult, hz: f64) -> f64 {
    design
        .correction
        .iter()
        .min_by(|a, b| (a.hz - hz).abs().total_cmp(&(b.hz - hz).abs()))
        .expect("points")
        .db
}

fn flat_target() -> TargetParams {
    TargetParams {
        bass_db: 0.0,
        tilt_db_at_20k: 0.0,
        treble_db: 0.0,
    }
}

fn known_profile(bands: Vec<ParametricBand>, preamp_db: f32) -> Profile {
    Profile {
        schema_version: SCHEMA_VERSION,
        kind: PROFILE_KIND.to_string(),
        id: "known-filter".to_string(),
        name: "Known filter".to_string(),
        output: OutputBinding::portable(48_000),
        correction: Correction::Room(ProfileRoomRef {
            channel_delay_ms: Default::default(),
            profile_id: "known-filter".to_string(),
            path: "room/known-filter/profile.json".to_string(),
            sha256: "a".repeat(64),
            bands,
            preamp_db,
            target: None,
            saved_targets: Vec::new(),
        }),
        eq: ProfileEq {
            target: TargetRef::from_preset(TargetPreset::Flat),
        },
        safety: Safety::default(),
        latency_mode: LatencyMode::ZeroLatency,
        provenance: Vec::new(),
        extra: Default::default(),
    }
}

fn normal_caps() -> RoomCapsInput {
    RoomCapsInput {
        max_boost_db: 3.0,
        ..RoomCapsInput::default()
    }
}
