//! Allocation-free monitor-correction processing core.
//!
//! This module deliberately has no dependency on the plugin host or on
//! `nice-plug`. The offline tests drive it directly, and the host wrapper in
//! [`crate::MonitorCorrection`] only lifts host buffers into channel slices.
//!
//! The dedicated room/headphone Correction stage lives in `nf-correction` and
//! runs first; this module owns the plugin's **target/EQ** bank that follows
//! it (target curve, user EQ and safety headroom). Filter coefficients come
//! from [`nf_eq::BiquadCoeffs`] and the stage order follows [`nf_eq::EqEngine`]
//! exactly: graphic peaking bands first, then enabled parametric bands, with
//! the EQ preamp applied before the stages. The plugin keeps its own filter
//! state instead of reusing `EqEngine` so it can:
//!
//! * reset state on the audio thread (no allocation in `Plugin::reset`),
//! * flush denormals in the recursive state, not only at the output, and
//! * guarantee that a non-finite input can never poison the filter state.
//!
//! The correction and EQ banks are swapped together through a lock-free
//! triple buffer as a [`BankSet`]; no coefficients are ever computed on the
//! audio thread.
#![allow(clippy::wildcard_imports)]

use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::Arc;

use nf_correction::{
    CorrectionBank as CorrectionCoreBank, CorrectionStage, BYPASS_CROSSFADE_MS,
    FRACTIONAL_DELAY_LATENCY_SAMPLES,
};
/// The headroom search and its limits live in `nf-eq`, shared with the desktop.
use nf_eq::headroom::{composite_peak, headroom_gain_db};
use nf_eq::{
    BiquadCoeffs, Channel, EqError, FilterKind, GlobalEq, GRAPHIC_BAND_COUNT,
    GRAPHIC_FREQUENCIES_HZ, MAX_PARAMETRIC_BANDS,
};

/// Minimum supported sample rate, matching `nf_eq::EqEngine`.
pub const MIN_SAMPLE_RATE: u32 = 8_000;
/// Maximum supported sample rate, matching `nf_eq::EqEngine`.
pub const MAX_SAMPLE_RATE: u32 = 384_000;
mod banks;
mod eq_bank;
mod levels;
mod monitor;
mod settings;

pub(crate) use banks::*;
pub(crate) use eq_bank::*;
use levels::Levels;
pub(crate) use monitor::*;
pub(crate) use settings::*;

#[cfg(test)]
mod tests;
