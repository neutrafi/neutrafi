//! The COM layer: the audio processing object's interfaces, its aggregation
//! rules and its class factory. Windows only.
//!
//! Every entry point catches unwinds. `APOProcess` does no allocation, locking,
//! logging or OS call; the rest may do file and COM work.

#![allow(non_snake_case)]

mod apo;
mod endpoint;
mod factory;
mod fx;
mod lifecycle;
mod object;
mod session;
mod unknown;
mod wave;

#[cfg(test)]
mod tests;

pub use factory::{DllCanUnloadNow, DllGetClassObject};

use crate::log::{EffectLog, EventLog};
use crate::paths::data_dir;
use nf_audio_windows::ids::effect_log_path;
use std::panic::{self, AssertUnwindSafe};
use std::sync::Mutex;
use windows::core::{GUID, HRESULT};

pub const S_OK: HRESULT = HRESULT(0);
pub const S_FALSE: HRESULT = HRESULT(1);
pub const E_POINTER: HRESULT = HRESULT(0x8000_4003_u32 as i32);
pub const E_INVALIDARG: HRESULT = HRESULT(0x8007_0057_u32 as i32);
pub const E_NOINTERFACE: HRESULT = HRESULT(0x8000_4002_u32 as i32);
pub const E_NOTIMPL: HRESULT = HRESULT(0x8000_4001_u32 as i32);
pub const E_FAIL: HRESULT = HRESULT(0x8000_4005_u32 as i32);
pub const E_OUTOFMEMORY: HRESULT = HRESULT(0x8007_000E_u32 as i32);
pub const CLASS_E_NOAGGREGATION: HRESULT = HRESULT(0x8004_0110_u32 as i32);
pub const CLASS_E_CLASSNOTAVAILABLE: HRESULT = HRESULT(0x8004_0111_u32 as i32);

/// `audioenginebaseapo.h` error codes.
pub const APOERR_FORMAT_NOT_SUPPORTED: HRESULT = HRESULT(0x887D_0003_u32 as i32);
pub const APOERR_NOT_INITIALIZED: HRESULT = HRESULT(0x887D_0002_u32 as i32);
pub const APOERR_ALREADY_UNLOCKED: HRESULT = HRESULT(0x887D_0006_u32 as i32);
pub const APOERR_NUM_CONNECTIONS_INVALID: HRESULT = HRESULT(0x887D_0007_u32 as i32);

/// `APO_BUFFER_FLAGS` values.
pub const BUFFER_VALID: i32 = 1;
pub const BUFFER_SILENT: i32 = 2;

pub const IID_IUNKNOWN: GUID = GUID::from_u128(0x00000000_0000_0000_c000_000000000046);
pub const IID_ICLASSFACTORY: GUID = GUID::from_u128(0x00000001_0000_0000_c000_000000000046);
pub const IID_IAPO: GUID = GUID::from_u128(0xfd7f2b29_24d0_4b5c_b177_592c39f9ca10);
pub const IID_IAPORT: GUID = GUID::from_u128(0x9e1d6a6d_ddbc_4e95_a4c7_ad64ba37846c);
pub const IID_IAPOCFG: GUID = GUID::from_u128(0x0e5ed805_aba6_49c3_8f9a_2b8c889c4fa8);
pub const IID_ISYSEFFECTS: GUID = GUID::from_u128(0x5fa00f27_add6_499a_8a9d_6b98521fa75b);
pub const IID_ISYSEFFECTS2: GUID = GUID::from_u128(0xbafe99d2_7436_44ce_9e0e_4d89afbfff56);
pub const IID_ISYSEFFECTS3: GUID = GUID::from_u128(0xc58b31cd_fc6a_4255_bc1f_ad29bb0a4a17);

/// The three effect CLSIDs, as `nf_audio_windows::ids` registers them.
pub const CLSID_ENDPOINT: GUID = GUID::from_u128(0x6352742c_3c92_4d21_8b7a_0676f34a422b);
pub const CLSID_STREAM: GUID = GUID::from_u128(0x9eac4346_bb63_4731_a8f8_836c55a74952);
pub const CLSID_MODE: GUID = GUID::from_u128(0x853fddd6_bed3_4200_9ed8_086a16c79854);

/// Runs `body` and turns an unwind into `fallback`, so no panic crosses into audiodg.exe.
pub fn guarded<T>(fallback: T, body: impl FnOnce() -> T) -> T {
    panic::catch_unwind(AssertUnwindSafe(body)).unwrap_or(fallback)
}

/// Writes one line to the DLL's log. Failures are dropped: logging never stops audio.
pub(super) fn log_event(text: &str) {
    EffectLog::new(effect_log_path(&data_dir())).event(text);
}

/// Classes of error already logged in this process, so each is logged once.
static REPORTED: Mutex<Vec<&'static str>> = Mutex::new(Vec::new());

/// Logs `text` the first time an error of `class` happens in this process.
pub(super) fn report_once(class: &'static str, text: &str) {
    let mut reported = REPORTED
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    if reported.contains(&class) {
        return;
    }
    reported.push(class);
    drop(reported);
    log_event(text);
}
