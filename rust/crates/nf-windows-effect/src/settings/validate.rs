//! Range checks on the settings. The limits are the ones the desktop app and
//! the existing `nf-eq` / `nf-correction` / `nf-live` validation enforce; the
//! three the desktop alone enforces are repeated here with the desktop as source.

use super::SettingsError;
use nf_eq::ParametricEq;
use nf_live::{
    build_live_chain, LiveParams, MAX_BALANCE, MAX_LIMITER_CEILING_DBFS, MAX_TRIM_DB,
    MIN_LIMITER_CEILING_DBFS, MIN_TRIM_DB,
};
use std::ops::RangeInclusive;

/// Compare level offset, as the desktop's Compare step accepts it.
const COMPARE_OFFSET_DB: RangeInclusive<f32> = -12.0..=12.0;
/// Channel alignment, as the correction stage accepts it.
const CHANNEL_DELAY_MS: RangeInclusive<f32> = 0.0..=20.0;
/// Check level offset, as the desktop's Check tab accepts it.
const CHECK_OFFSET_DB: RangeInclusive<f32> = -40.0..=6.0;
/// Check mix matrix entries, as the desktop derives them from its mix choice.
const CHECK_MATRIX: RangeInclusive<f32> = 0.0..=1.0;

fn within(key: &'static str, value: f32, range: &RangeInclusive<f32>) -> Result<(), SettingsError> {
    if value.is_finite() && range.contains(&value) {
        Ok(())
    } else {
        Err(SettingsError::Invalid(key))
    }
}

/// Checks every value the chain plays. Keys are named in the error, values never.
pub fn validate(params: &LiveParams) -> Result<(), SettingsError> {
    within(
        "compareOffsetDb",
        params.compare_offset_db,
        &COMPARE_OFFSET_DB,
    )?;
    for delay in params.channel_delay_ms {
        within("channelDelayMs", delay, &CHANNEL_DELAY_MS)?;
    }
    if params.channel_delay_ms[0] > 0.0 && params.channel_delay_ms[1] > 0.0 {
        return Err(SettingsError::Invalid("channelDelayMs"));
    }
    within(
        "limiterCeilingDbfs",
        params.limiter_ceiling_dbfs,
        &(MIN_LIMITER_CEILING_DBFS..=MAX_LIMITER_CEILING_DBFS),
    )?;
    let route = params.route;
    if route.channels[0] == route.channels[1] {
        return Err(SettingsError::Invalid("route.channels"));
    }
    within("route.trimDb", route.trim_db, &(MIN_TRIM_DB..=MAX_TRIM_DB))?;
    if !(-MAX_BALANCE..=MAX_BALANCE).contains(&route.balance) {
        return Err(SettingsError::Invalid("route.balance"));
    }
    params
        .correction
        .validate()
        .map_err(|_| SettingsError::Invalid("correction"))?;
    if let Some(night) = &params.night {
        for (index, band) in night.iter().enumerate() {
            band.validate(index)
                .map_err(|_| SettingsError::Invalid("night"))?;
        }
    }
    ParametricEq {
        enabled: true,
        bands: params.target.clone(),
    }
    .validate()
    .map_err(|_| SettingsError::Invalid("target"))?;
    params
        .eq
        .validate()
        .map_err(|_| SettingsError::Invalid("eq"))?;
    if let Some(check) = &params.check {
        within("check.offsetDb", check.offset_db, &CHECK_OFFSET_DB)?;
        for entry in check.matrix {
            within("check.matrix", entry, &CHECK_MATRIX)?;
        }
        if let Some(curve) = &check.curve {
            curve
                .validate()
                .map_err(|_| SettingsError::Invalid("check.curve"))?;
        }
    }
    Ok(())
}

/// [`validate`], then the same build the audio side makes at `rate`. Anything
/// that builds is accepted; anything else is refused.
pub fn validate_for_rate(params: &LiveParams, rate: u32) -> Result<(), SettingsError> {
    validate(params)?;
    build_live_chain(params, rate)
        .map(drop)
        .map_err(|_| SettingsError::Invalid("chain"))
}
