//! IAudioSystemEffects, 2 and 3: the engine asks which system effects the output
//! has. Neutrafi reports none; the correction is the endpoint's own effect.

use super::unknown::{iface_addref, iface_qi, iface_release};
use super::{guarded, E_FAIL, E_NOTIMPL, E_POINTER, S_OK};
use std::ffi::c_void;
use windows::core::{IUnknown_Vtbl, GUID, HRESULT};
use windows::Win32::Foundation::HANDLE;
use windows::Win32::Media::Audio::Apo::{
    IAudioSystemEffects2_Vtbl, IAudioSystemEffects3_Vtbl, IAudioSystemEffects_Vtbl,
    AUDIO_SYSTEMEFFECT, AUDIO_SYSTEMEFFECT_STATE,
};

pub(super) static FX_VTBL: IAudioSystemEffects3_Vtbl = IAudioSystemEffects3_Vtbl {
    base__: IAudioSystemEffects2_Vtbl {
        base__: IAudioSystemEffects_Vtbl {
            base__: IUnknown_Vtbl {
                QueryInterface: iface_qi,
                AddRef: iface_addref,
                Release: iface_release,
            },
        },
        GetEffectsList: get_effects_list,
    },
    GetControllableSystemEffectsList: get_controllable_effects_list,
    SetAudioSystemEffectState: set_audio_system_effect_state,
};

extern "system" fn get_effects_list(
    _this: *mut c_void,
    effect_ids: *mut *mut GUID,
    count: *mut u32,
    _event: HANDLE,
) -> HRESULT {
    guarded(E_FAIL, || {
        if effect_ids.is_null() || count.is_null() {
            return E_POINTER;
        }
        // SAFETY: the engine passes writable out pointers.
        unsafe {
            *effect_ids = std::ptr::null_mut();
            *count = 0;
        }
        S_OK
    })
}

extern "system" fn get_controllable_effects_list(
    _this: *mut c_void,
    effects: *mut *mut AUDIO_SYSTEMEFFECT,
    count: *mut u32,
    _event: HANDLE,
) -> HRESULT {
    guarded(E_FAIL, || {
        if effects.is_null() || count.is_null() {
            return E_POINTER;
        }
        // SAFETY: the engine passes writable out pointers.
        unsafe {
            *effects = std::ptr::null_mut();
            *count = 0;
        }
        S_OK
    })
}

extern "system" fn set_audio_system_effect_state(
    _this: *mut c_void,
    _effect_id: GUID,
    _state: AUDIO_SYSTEMEFFECT_STATE,
) -> HRESULT {
    guarded(E_FAIL, || E_NOTIMPL)
}
