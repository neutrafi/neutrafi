//! Pure computations shared by the desktop control side and any engine that
//! rebuilds the chain from [`crate::LiveParams`]: the Correction bank with its
//! Night shelves, and the whole-chain headroom of both branches.

use nf_correction::{
    chain_headroom, with_compare_offset, ChainHeadroom, CorrectionBank, CorrectionSettings,
    CorrectionSource, NIGHT_STAGES,
};
use nf_eq::{EqEngine, ParametricBand};

/// The Night shelves for `settings` at the user's Night `amount` and the
/// listening `night_volume`. Night only applies to a room correction.
pub fn night_bands_for(
    settings: &CorrectionSettings,
    night_amount: f32,
    night_volume: f32,
) -> Option<[ParametricBand; NIGHT_STAGES]> {
    if settings.source == CorrectionSource::Room {
        nf_correction::night_bands(night_amount, night_volume)
    } else {
        None
    }
}

/// Compile a Correction bank at `sample_rate` with the given Night shelves.
pub fn build_bank(
    sample_rate: u32,
    settings: &CorrectionSettings,
    night: Option<[ParametricBand; NIGHT_STAGES]>,
) -> Result<CorrectionBank, String> {
    CorrectionBank::from_settings_with_night(sample_rate, settings, night)
        .map_err(|error| error.to_string())
}

/// Headroom both branches play with: automatic when `auto_gain` is on and the
/// EQ engine exists, then the Listen-step compare offset folded in.
pub fn applied_headroom(
    bank: &CorrectionBank,
    engine: Option<&EqEngine>,
    auto_gain: bool,
    compare_offset_db: f32,
) -> ChainHeadroom {
    let applied = match (engine, auto_gain) {
        (Some(engine), true) => chain_headroom(bank, engine),
        _ => ChainHeadroom::default(),
    };
    with_compare_offset(applied, compare_offset_db)
}
