//! Hand-off types between the control side and the live chain: the
//! audio-thread handles of a session, and the packets that carry EQ and
//! Check changes across the lock-free triple buffers.

use crate::SharedRoute;
use nf_correction::{ChainHeadroom, Consumer, CorrectionBank, CorrectionStage};
use nf_eq::EqEngine;
use std::sync::atomic::{AtomicBool, AtomicU32};
use std::sync::Arc;

/// Audio-thread handles created by `CorrectionControl::prepare_session`.
pub struct CorrectionRuntime {
    pub stage: CorrectionStage,
    pub consumer: Consumer<CorrectionBank>,
    pub bypassed: Arc<AtomicBool>,
    /// While set, a bypass takes out the correction only and the EQ stays.
    pub compare: Arc<AtomicBool>,
    /// The EQ engine at the session rate, owned by the audio thread.
    pub eq: Box<EqEngine>,
    /// Whole-chain headroom of both branches that goes with `eq`.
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
    /// Set by the control side when what it published last is the sound of
    /// another output, which must start without a fade from the old one.
    pub new_output: Arc<AtomicBool>,
    /// Check-stage packets (mix, gain, emulation), adopted after the EQ.
    pub check: Consumer<CheckPacket>,
    /// How the output is used, shared with the control side.
    pub route: Arc<SharedRoute>,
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

/// What the audio thread adopts, as one unit.
#[derive(Clone)]
pub struct CheckPacket {
    /// Identity of the emulation; bumps whenever `engine` changes.
    pub seq: u64,
    /// The emulation filters at the session rate, or none.
    pub engine: Option<Box<EqEngine>>,
    /// `out_l = m[0] l + m[1] r`, `out_r = m[2] l + m[3] r`.
    pub matrix: [f32; 4],
    /// The user's level, as a linear gain. The plain sound plays at it too.
    pub gain: f32,
    /// Linear gain that belongs to `engine` alone, on top of `gain`: the level
    /// match, and the engine's own headroom given back.
    pub make_up: f32,
}

impl CheckPacket {
    pub const IDENTITY: [f32; 4] = [1.0, 0.0, 0.0, 1.0];
}

impl Default for CheckPacket {
    fn default() -> Self {
        Self {
            seq: 0,
            engine: None,
            matrix: Self::IDENTITY,
            gain: 1.0,
            make_up: 1.0,
        }
    }
}
