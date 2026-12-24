//! Neutrafi room-correction offline bench.
//!
//! `nf-room` is the clean, offline-testable core of Neutrafi's room-correction
//! track. It performs **no** device access, audio I/O or UI work: the caller
//! hands it samples, text files and paths, and gets numbers back.
//!
//! The R0 deliverables are:
//!
//! * [`sweep`] — Farina exponential sine sweep, matched inverse filter and FFT
//!   deconvolution to an impulse response.
//! * [`image_source`] — deterministic shoebox image-source rooms (Allen &
//!   Berkley) with per-wall absorption or an RT60 target, fractional delays and
//!   optional noise at a requested SNR.
//! * [`analysis`] — direct-sound detection, magnitude response, fractional
//!   octave smoothing, frequency-dependent windowing, Schroeder RT60 (T20/T30)
//!   and an SNR estimate.
//! * [`mic`] — REW/UMIK-style microphone calibration parsing and the canonical
//!   `-response_db`, normalised at 1 kHz, with no extrapolation.
//! * [`import`] — mono WAV impulse responses and REW text (Hz, SPL, phase)
//!   exports with line-numbered errors. Proprietary `.mdat`/`.req` files are
//!   deliberately rejected.
//! * [`export`] — impulse-response samples as 32-bit float WAV, written to any
//!   seekable writer the caller opens.
//! * [`design`] — a preview of the R1 minimum-phase peaking-IIR designer with
//!   boost/cut caps and narrow-null protection.
//! * [`schema`] — the versioned room-profile document from the integration
//!   plan. Room data is kept in `nf-room`, separate from `nf-profile`.
//!
//! Everything is pure Rust and deterministic. Synthetic rooms are seeded; the
//! only nondeterminism is the caller's own input.
//!
//! # Licence and clean-room statement
//!
//! The crate is AGPL-3.0-only. The methods implemented here come from public
//! papers and standards (Farina, Allen & Berkley, Schroeder, Sabine/Eyring,
//! RBJ biquads). No proprietary project format, curve or binary is parsed.
//! Room correction is kept independent of headphone correction: nothing here
//! derives a headphone target from room data.

#![forbid(unsafe_code)]

pub mod analysis;
pub mod bands;
pub mod convergence;
pub mod design;
pub mod export;
pub mod fft;
pub mod image_source;
pub mod import;
pub mod live;
pub mod locate;
pub mod loudness;
pub mod mic;
pub mod phone_model;
pub mod phone_transfer;
pub mod scenario;
pub mod schema;
pub mod sweep;
#[cfg(test)]
mod test_support;
mod text;
pub mod timing;

pub use analysis::{
    analyze, band_snr, detect_direct, estimate_snr_db, fractional_octave_smoothing,
    frequency_dependent_window, log_frequencies, magnitude_spectrum, reference_level_db,
    rt60_bands, rt60_from_ir, schroeder_edc_db, smoothed_file_curve, window_direct_sound,
    AnalysisError, BandSnr, DirectSound, IrAnalysis, MagnitudeSpectrum, Rt60Band, Rt60Result,
    BAND_SNR_MIN_DB,
};
pub use bands::{band_levels, BandLevel, BandLevels};
pub use convergence::{spatial_convergence, Convergence, ConvergenceError};
pub use design::{
    band_poles_inside_unit_circle, design_filter, deviation_metrics, narrow_nulls,
    predicted_correction_db, smeared_nulls, DesignError, DesignRequest, DeviationMetrics,
    FilterCaps, FilterDesign, RoomBand,
};
pub use image_source::{
    add_white_noise, NoiseSpec, RoomError, ShoeboxDimensions, ShoeboxRoom, Vec3, WallAbsorption,
    SPEED_OF_SOUND_M_S,
};
pub use import::{
    import_rew_file, import_wav_channels, import_wav_ir, parse_rew_text, ImportError, ImportedIr,
    ImportedWav, RewExport,
};
pub use loudness::{k_weighting_db, loudness_offset_db, pink_loudness_db, LoudnessError};
pub use mic::{MicCalibration, MicError, MicPoint, MicPolarity};
pub use phone_model::{
    shipped_table as shipped_phone_table, PhoneCompensation, PhoneCompensationError,
    PhoneCompensationTable, PhoneMicPlan, PhoneResponsePoint,
};
pub use schema::{
    RoomChannel, RoomDevice, RoomFilter, RoomFilterBand, RoomFilterKind, RoomMeasurement,
    RoomMicRef, RoomPositionIndex, RoomProfile, RoomProfileError, RoomSidecar, RoomTarget,
    RoomTargetPoint, RoomVerification, MAX_ROOM_BOOST_DB, MAX_ROOM_CUT_DB, MAX_ROOM_FILTER_BANDS,
    ROOM_PROFILE_KIND, ROOM_PROFILE_SCHEMA_VERSION,
};
pub use sweep::{deconvolve, inverse_filter, Deconvolution, SweepError, SweepSpec};
