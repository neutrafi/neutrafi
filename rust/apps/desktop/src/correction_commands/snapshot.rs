use super::{
    AppHandle, Arc, AtomicBool, AtomicU32, ChainHeadroom, CheckPacket, Consumer, CorrectionBank,
    CorrectionSettings, CorrectionStage, Emitter, EqEngine, Serialize,
};

/// Tauri event emitted whenever the live Correction stage changes.
///
/// The desktop UI and the remote phone both drive the same
/// [`CorrectionControl`]; this event is the single refresh signal for the
/// desktop window.
pub const CORRECTION_EVENT: &str = "correction://changed";

/// Publish a snapshot to any listening desktop window.
pub fn emit_correction(app: &AppHandle, snapshot: &CorrectionSnapshot) {
    let _ = app.emit(CORRECTION_EVENT, snapshot);
    crate::tray::sync(app, snapshot);
    crate::bit_perfect::sync(app);
}

/// Audio-thread handles created by [`CorrectionControl::prepare_session`].
pub struct CorrectionRuntime {
    pub stage: CorrectionStage,
    pub consumer: Consumer<CorrectionBank>,
    pub bypassed: Arc<AtomicBool>,
    /// The EQ engine at the session rate, owned by the audio thread.
    pub eq: Box<EqEngine>,
    /// Whole-chain headroom of both branches that goes with `EQ`.
    pub headroom: ChainHeadroom,
    /// Later EQ and headroom updates, adopted together.
    pub eq_consumer: Consumer<EqPacket>,
    /// The audio thread stores its actual sample rate here in `prepare`.
    pub live_rate: Arc<AtomicU32>,
    /// Software volume level shared with the control side.
    pub software_volume: Arc<AtomicU32>,
    /// Software mute shared with the control side.
    pub software_muted: Arc<AtomicBool>,
    /// Whether the active output owns its volume, shared with the control side.
    pub hardware_volume: Arc<AtomicBool>,
    /// Whether the active output owns its mute, shared with the control side.
    pub hardware_mute: Arc<AtomicBool>,
    /// Active profile limiter ceiling in dBFS as f32 bits.
    pub limiter_ceiling_dbfs: Arc<AtomicU32>,
    /// Bumped once per output block with a sample at or past 0 dBFS.
    pub clip_blocks: Arc<AtomicU32>,
    /// Check-stage packets (mix, gain, emulation), adopted after the EQ.
    pub check: Consumer<CheckPacket>,
}

/// An EQ engine and the whole-chain headroom of both branches computed for it,
/// published as one unit so the audio thread can never apply one without the
/// other.
///
/// `engine` is `None` only in the initial buffer contents and when the engine
/// could not be built (the audio thread then keeps what it has).
#[derive(Clone)]
pub struct EqPacket {
    pub seq: u64,
    pub engine: Option<Box<EqEngine>>,
    pub headroom: ChainHeadroom,
}

/// UI/diagnostics view of the Correction stage.
#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CorrectionSnapshot {
    pub settings: CorrectionSettings,
    pub bypassed: bool,
    /// Listen-step loudness offset in dB, folded into one branch gain so both
    /// Compare branches play at matched loudness. 0 when the step is closed.
    pub compare_offset_db: f32,
    /// Total automatic attenuation of the branch currently heard, in dB (<= 0):
    /// the active branch when correction is on and not bypassed, else the bypass
    /// branch. Each is the correction preamp plus that branch's own whole-chain
    /// headroom (correction, target and user boosts together), so the level may
    /// change when Compare is held. With `safety.autoGain` off it is the
    /// cascade-only value, as before.
    pub headroom_db: f32,
    /// Total automatic attenuation of the active (correction on) branch, in dB.
    pub active_headroom_db: f32,
    /// Total automatic attenuation of the bypass (correction off) branch, in dB.
    pub bypass_headroom_db: f32,
    pub preamp_db: f32,
    pub peak_gain_db: f32,
    pub peak_frequency_hz: f32,
    pub stage_count: usize,
    pub sample_rate: u32,
    /// Applied "Align arrival times" delay, (left, right) in milliseconds.
    pub channel_delay_ms: [f32; 2],
}

/// Result of [`CorrectionControl::bypass_crossfade_selftest`].
#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CrossfadeSelfTest {
    /// True when the bypass path settled inside the crossfade window.
    pub completed: bool,
    /// Time from the bypass switch until the output stayed on the reference.
    pub settle_ms: f64,
    /// Largest absolute error after the switch, in full-scale units.
    pub max_error: f64,
}

/// Absolute tolerance used to decide the bypass path has settled.
pub(crate) const CROSSFADE_TOLERANCE: f64 = 1e-4;
