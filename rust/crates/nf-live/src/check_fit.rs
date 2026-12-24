//! Check stage fit and packet: the level match and headroom of a device
//! emulation curve at a rate, and the packet the audio thread adopts.

use crate::CheckPacket;
use nf_eq::headroom::{composite_peak, headroom_gain_db};
use nf_eq::{response_frequencies, EqEngine, EqError, GlobalEq, MAX_PREAMP_DB, MIN_PREAMP_DB};

/// Linear gain of `db` decibels.
pub fn db_to_gain(db: f32) -> f32 {
    10.0_f32.powf(db / 20.0)
}

/// Correction cap for an emulation: its filters plus the automatic level
/// match never boost any frequency past +6 dB. The match cuts at most 12 dB
/// for loudness, and as much as the boost cap needs beyond that.
pub const MAX_BOOST_DB: f32 = 6.0;
pub const MAX_CUT_DB: f32 = 12.0;

/// An emulation curve fitted for one rate.
pub struct EmulationFit {
    /// The curve with its headroom preamp.
    pub curve: GlobalEq,
    /// Automatic level match applied to the emulation, in dB.
    pub match_db: f32,
    /// Make-up gain in dB after the filters: the match and the headroom
    /// preamp given back.
    pub gain_db: f32,
}

/// Level-match and headroom-fit `curve` for playback at `rate`. Control-thread
/// only: it builds an engine and searches the composite peak.
pub fn fit_emulation(mut curve: GlobalEq, rate: u32) -> Result<EmulationFit, EqError> {
    let engine = EqEngine::new(rate, 2, curve.clone())?;
    let response = |channel: usize, hz: f32| engine.channel_response_db(channel, hz);
    // Level match on the average response where every device plays, as far as
    // the boost cap allows: a thin device plays quieter rather than with a
    // peak past +6 dB.
    let grid = response_frequencies(100.0, 10_000.0, 64);
    let mean = grid
        .iter()
        .map(|hz| (response(0, *hz) + response(1, *hz)) / 2.0)
        .sum::<f32>()
        / grid.len() as f32;
    let (peak_db, _) = composite_peak(rate, response);
    let match_db = (-mean)
        .clamp(-MAX_CUT_DB, MAX_BOOST_DB)
        .min(MAX_BOOST_DB - peak_db);
    // Headroom inside the engine, so a caller that plays it with the engine's
    // own clip never engages it; the gain after the filters gives it back.
    let preamp_db =
        (curve.preamp_db + headroom_gain_db(peak_db)).clamp(MIN_PREAMP_DB, MAX_PREAMP_DB);
    let gain_db = match_db + (curve.preamp_db - preamp_db);
    curve.preamp_db = preamp_db;
    Ok(EmulationFit {
        curve,
        match_db,
        gain_db,
    })
}

/// The Check packet for a curve (or none), built at `rate`. An engine that
/// fails to build is left out, as the audio thread then plays the plain path.
pub fn check_packet(
    seq: u64,
    curve: Option<&GlobalEq>,
    rate: u32,
    matrix: [f32; 4],
    gain: f32,
    make_up: f32,
) -> CheckPacket {
    let engine = curve.and_then(|curve| EqEngine::new(rate, 2, curve.clone()).ok().map(Box::new));
    CheckPacket {
        seq,
        engine,
        matrix,
        gain,
        make_up,
    }
}
