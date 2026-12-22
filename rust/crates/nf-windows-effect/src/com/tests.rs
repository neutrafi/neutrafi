//! In-process tests, run on Windows only (CI runs them). They drive the DLL's own
//! exports the way the audio engine does: the class factory from
//! `DllGetClassObject`, an object created through it, `Initialize` with a device
//! collection, `LockForProcess`, then `APOProcess`. The device collection and the
//! media types are fakes. Every file lives in a temporary data folder.

use super::unknown::owner_of;
use super::{
    DllCanUnloadNow, DllGetClassObject, BUFFER_VALID, CLSID_ENDPOINT, CLSID_MODE, CLSID_STREAM,
    IID_IAPO, S_OK,
};
use crate::fixtures::{params, TempDir};
use crate::paths::data_dir;
use nf_audio_windows::ids::{
    effect_state_path, live_lock_path, live_settings_path, APO_INTERFACE, ENDPOINT_EFFECT_CLSID,
    MODE_HOST_CLSID, STREAM_HOST_CLSID,
};
use nf_audio_windows::state::{parse_state, SettingsStatus};
use std::ffi::c_void;
use std::fs::{self, File, OpenOptions};
use std::mem::{size_of, ManuallyDrop};
use std::os::windows::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};
use std::ptr;
use std::sync::atomic::Ordering;
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::thread::sleep;
use std::time::{Duration, Instant};
use windows::core::{implement, IUnknown, Interface, Ref, BOOL, GUID, PWSTR};
use windows::Win32::Foundation::{E_INVALIDARG, E_NOTIMPL};
use windows::Win32::Media::Audio::Apo::{
    APOInitBaseStruct, APOInitSystemEffects2, IAudioMediaType, IAudioMediaType_Impl,
    IAudioProcessingObject, IAudioProcessingObjectConfiguration, IAudioProcessingObjectRT,
    APO_BUFFER_FLAGS, APO_CONNECTION_BUFFER_TYPE_ALLOCATED, APO_CONNECTION_DESCRIPTOR,
    APO_CONNECTION_PROPERTY, UNCOMPRESSEDAUDIOFORMAT,
};
use windows::Win32::Media::Audio::{
    IMMDevice, IMMDeviceCollection, IMMDeviceCollection_Impl, IMMDevice_Impl, DEVICE_STATE,
    DEVICE_STATE_ACTIVE, WAVEFORMATEX,
};
use windows::Win32::System::Com::StructuredStorage::PROPVARIANT;
use windows::Win32::System::Com::{CoTaskMemAlloc, IClassFactory, CLSCTX, STGM};
use windows::Win32::UI::Shell::PropertiesSystem::IPropertyStore;

const RATE: u32 = 48_000;
const BLOCK: usize = 480;
const MAX_FRAMES: u32 = 1024;
const ENDPOINT: &str = "{0A1B2C3D-4E5F-4A6B-8C7D-9E0F1A2B3C4D}";

/// One render endpoint, as the engine's device collection reports it.
#[implement(IMMDevice)]
struct FakeDevice {
    id: String,
}

impl IMMDevice_Impl for FakeDevice_Impl {
    fn Activate(
        &self,
        _iid: *const GUID,
        _context: CLSCTX,
        _params: *const PROPVARIANT,
        _interface: *mut *mut c_void,
    ) -> windows::core::Result<()> {
        Err(E_NOTIMPL.into())
    }

    fn OpenPropertyStore(&self, _access: STGM) -> windows::core::Result<IPropertyStore> {
        Err(E_NOTIMPL.into())
    }

    fn GetId(&self) -> windows::core::Result<PWSTR> {
        let wide: Vec<u16> = self.id.encode_utf16().chain([0]).collect();
        // SAFETY: the allocation is sized for the string and the caller frees it with CoTaskMemFree.
        let memory = unsafe { CoTaskMemAlloc(wide.len() * size_of::<u16>()) }.cast::<u16>();
        if memory.is_null() {
            return Err(windows::core::Error::from(E_INVALIDARG));
        }
        // SAFETY: `memory` holds `wide.len()` u16 values, as allocated above.
        unsafe { std::ptr::copy_nonoverlapping(wide.as_ptr(), memory, wide.len()) };
        Ok(PWSTR(memory))
    }

    fn GetState(&self) -> windows::core::Result<DEVICE_STATE> {
        Ok(DEVICE_STATE_ACTIVE)
    }
}

/// A collection whose only device is the endpoint, so it is the last one.
#[implement(IMMDeviceCollection)]
struct FakeCollection {
    device: IMMDevice,
}

impl IMMDeviceCollection_Impl for FakeCollection_Impl {
    fn GetCount(&self) -> windows::core::Result<u32> {
        Ok(1)
    }

    fn Item(&self, index: u32) -> windows::core::Result<IMMDevice> {
        if index == 0 {
            Ok(self.device.clone())
        } else {
            Err(E_INVALIDARG.into())
        }
    }
}

/// A float32 stereo media type at 48 kHz.
#[implement(IAudioMediaType)]
struct FakeFormat {
    format: WAVEFORMATEX,
}

impl IAudioMediaType_Impl for FakeFormat_Impl {
    fn IsCompressedFormat(&self) -> windows::core::Result<BOOL> {
        Ok(BOOL(0))
    }

    fn IsEqual(&self, _other: Ref<IAudioMediaType>) -> windows::core::Result<u32> {
        Err(E_NOTIMPL.into())
    }

    fn GetAudioFormat(&self) -> *mut WAVEFORMATEX {
        (&raw const self.format).cast_mut()
    }

    fn GetUncompressedAudioFormat(
        &self,
        _format: *mut UNCOMPRESSEDAUDIOFORMAT,
    ) -> windows::core::Result<()> {
        Err(E_NOTIMPL.into())
    }
}

fn float_stereo() -> FakeFormat {
    FakeFormat {
        format: WAVEFORMATEX {
            wFormatTag: 3,
            nChannels: 2,
            nSamplesPerSec: RATE,
            nAvgBytesPerSec: RATE * 8,
            nBlockAlign: 8,
            wBitsPerSample: 32,
            cbSize: 0,
        },
    }
}

/// A 1 kHz stereo sine at half scale, `frames` frames from frame `first`.
fn stereo_sine(first: usize, frames: usize) -> Vec<f32> {
    (first..first + frames)
        .flat_map(|n| {
            let phase = 2.0 * std::f64::consts::PI * 1000.0 * n as f64 / f64::from(RATE);
            let sample = (0.5 * phase.sin()) as f32;
            [sample, sample]
        })
        .collect()
}

fn level_db(signal: &[f32]) -> f64 {
    let mean = signal.iter().map(|s| f64::from(*s).powi(2)).sum::<f64>() / signal.len() as f64;
    10.0 * mean.log10()
}

fn bit_identical(a: &[f32], b: &[f32]) -> bool {
    a.len() == b.len() && a.iter().zip(b).all(|(x, y)| x.to_bits() == y.to_bits())
}

fn factory_object(clsid: &GUID) -> IUnknown {
    let mut raw: *mut c_void = std::ptr::null_mut();
    // SAFETY: the pointers are to live locals, as the export requires.
    let hr = unsafe { DllGetClassObject(clsid, &IClassFactory::IID, &raw mut raw) };
    assert_eq!(hr, S_OK, "DllGetClassObject");
    // SAFETY: a successful call returns one referenced IClassFactory.
    let factory = unsafe { IClassFactory::from_raw(raw) };
    // SAFETY: the factory is live and no outer unknown is given.
    unsafe { factory.CreateInstance(None) }.expect("CreateInstance")
}

fn write_settings(path: &Path, process: bool, preamp_db: f32) {
    let bytes = serde_json::to_vec(&params(process, preamp_db)).expect("json");
    nf_audio_windows::atomic::write_atomic(path, &bytes).expect("write settings");
}

fn wait_state(path: &Path, mut wanted: impl FnMut(&nf_audio_windows::state::EffectState) -> bool) {
    let deadline = Instant::now() + Duration::from_secs(2);
    loop {
        if let Ok(bytes) = fs::read(path) {
            if let Ok(state) = parse_state(&bytes) {
                if wanted(&state) {
                    return;
                }
            }
        }
        assert!(
            Instant::now() < deadline,
            "state file did not reach the wanted state"
        );
        sleep(Duration::from_millis(20));
    }
}

/// Holds a file with no sharing, as the app does with its lock file, so the DLL's probe sees it.
fn hold_lock(path: &Path) -> File {
    OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(false)
        .share_mode(0)
        .open(path)
        .expect("lock file")
}

/// An initialised, locked object that processes one stereo block at a time.
struct Session {
    cfg: IAudioProcessingObjectConfiguration,
    rt: IAudioProcessingObjectRT,
    next: usize,
}

impl Session {
    /// Opens an object for `clsid`, initialised for the endpoint `device` and locked at 48 kHz stereo float.
    fn open(clsid: &GUID, device: &str) -> Self {
        let apo: IAudioProcessingObject = factory_object(clsid)
            .cast()
            .expect("IAudioProcessingObject");
        let collection: IMMDeviceCollection = FakeCollection {
            device: FakeDevice {
                id: device.to_owned(),
            }
            .into(),
        }
        .into();
        // SAFETY: the struct is plain data, and all-zero is a valid value of it (null pointers, no collection).
        let mut init: APOInitSystemEffects2 = unsafe { std::mem::zeroed() };
        init.APOInit = APOInitBaseStruct {
            cbSize: size_of::<APOInitSystemEffects2>() as u32,
            clsid: GUID::zeroed(),
        };
        init.pDeviceCollection = ManuallyDrop::new(Some(collection));
        // SAFETY: `init` is a plain struct of the engine's layout, alive for the call.
        let bytes = unsafe {
            std::slice::from_raw_parts(
                (&raw const init).cast::<u8>(),
                size_of::<APOInitSystemEffects2>(),
            )
        };
        // SAFETY: `bytes` is the init struct, alive for the call and of the size the object expects.
        unsafe { apo.Initialize(bytes) }.expect("Initialize");
        // Take the collection back out of the struct and release it, once.
        drop(ManuallyDrop::into_inner(std::mem::replace(
            &mut init.pDeviceCollection,
            ManuallyDrop::new(None),
        )));

        let cfg: IAudioProcessingObjectConfiguration =
            apo.cast().expect("IAudioProcessingObjectConfiguration");
        let rt: IAudioProcessingObjectRT = apo.cast().expect("IAudioProcessingObjectRT");
        let format: IAudioMediaType = float_stereo().into();
        let descriptor = || APO_CONNECTION_DESCRIPTOR {
            Type: APO_CONNECTION_BUFFER_TYPE_ALLOCATED,
            pBuffer: 0,
            u32MaxFrameCount: MAX_FRAMES,
            // The descriptor's reference to the fake format is not released: the fake lives for the test.
            pFormat: ManuallyDrop::new(Some(format.clone())),
            u32Signature: 0,
        };
        let (input, output) = (descriptor(), descriptor());
        // SAFETY: both descriptors are live for the call, one per side.
        unsafe { cfg.LockForProcess(&[&raw const input], &[&raw const output]) }
            .expect("LockForProcess");
        Self { cfg, rt, next: 0 }
    }

    /// Processes the next block; returns the input and the output.
    fn block(&mut self) -> (Vec<f32>, Vec<f32>) {
        let input = stereo_sine(self.next, BLOCK);
        self.next += BLOCK;
        let mut output = vec![0.0_f32; BLOCK * 2];
        let in_prop = APO_CONNECTION_PROPERTY {
            pBuffer: input.as_ptr().addr(),
            u32ValidFrameCount: BLOCK as u32,
            u32BufferFlags: APO_BUFFER_FLAGS(BUFFER_VALID),
            u32Signature: 0,
        };
        let mut out_prop = APO_CONNECTION_PROPERTY {
            pBuffer: output.as_mut_ptr().addr(),
            u32ValidFrameCount: BLOCK as u32,
            u32BufferFlags: APO_BUFFER_FLAGS(BUFFER_VALID),
            u32Signature: 0,
        };
        let ins = [&raw const in_prop];
        let mut outs = [&raw mut out_prop];
        // SAFETY: both buffers hold BLOCK stereo frames and live for the call; each array holds one pointer.
        unsafe { self.rt.APOProcess(1, ins.as_ptr(), 1, outs.as_mut_ptr()) };
        (input, output)
    }

    /// Processes blocks until `span` has passed; returns the last block.
    fn run_for(&mut self, span: Duration) -> (Vec<f32>, Vec<f32>) {
        let end = Instant::now() + span;
        let mut last = self.block();
        while Instant::now() < end {
            last = self.block();
            sleep(Duration::from_millis(5));
        }
        last
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        // SAFETY: the object was locked in `open`; unlocking may fail only if it is already unlocked.
        let _ = unsafe { self.cfg.UnlockForProcess() };
    }
}

/// A GUID as setup writes it to the registry. `GUID::try_from` takes no braces.
fn registry_guid(text: &str) -> GUID {
    let bare = text
        .strip_prefix('{')
        .and_then(|text| text.strip_suffix('}'))
        .expect("the registry form has braces");
    GUID::try_from(bare).expect("a GUID")
}

#[test]
fn registered_ids_match_the_dll() {
    assert_eq!(registry_guid(ENDPOINT_EFFECT_CLSID), CLSID_ENDPOINT);
    assert_eq!(registry_guid(STREAM_HOST_CLSID), CLSID_STREAM);
    assert_eq!(registry_guid(MODE_HOST_CLSID), CLSID_MODE);
    assert_eq!(
        registry_guid(APO_INTERFACE),
        IID_IAPO,
        "setup registers the interface the DLL answers to"
    );
}

/// The data folder and the live objects are shared by the process: one test at a time.
static ONE_AT_A_TIME: Mutex<()> = Mutex::new(());

/// A temporary data folder for one test, with the files of `ENDPOINT`.
struct Data {
    device: String,
    settings: PathBuf,
    lock: PathBuf,
    state: PathBuf,
    _temp: TempDir,
    _turn: MutexGuard<'static, ()>,
}

fn data() -> Data {
    let turn = ONE_AT_A_TIME.lock().unwrap_or_else(PoisonError::into_inner);
    let temp = TempDir::new("com");
    std::env::set_var("NF_EFFECT_TEST_DATA_DIR", temp.path());
    let settings = live_settings_path(&data_dir(), ENDPOINT);
    let state = effect_state_path(&data_dir(), ENDPOINT);
    fs::create_dir_all(settings.parent().expect("live folder")).expect("live folder");
    fs::create_dir_all(state.parent().expect("state folder")).expect("state folder");
    Data {
        device: format!("{{0.0.0.00000000}}.{ENDPOINT}"),
        lock: live_lock_path(&data_dir(), ENDPOINT),
        settings,
        state,
        _temp: temp,
        _turn: turn,
    }
}

#[test]
fn a_fault_passes_sound_through_from_the_next_block() {
    let data = data();
    write_settings(&data.settings, true, -6.0);
    let _lock = hold_lock(&data.lock);
    let mut session = Session::open(&CLSID_ENDPOINT, &data.device);
    let (input, output) = session.run_for(Duration::from_millis(500));
    assert!(!bit_identical(&input, &output), "the effect is correcting");

    // What a panic in APOProcess leaves behind. The worker needs up to a tick to react, and
    // a chain that panics again would give one silent block after the other until then.
    // SAFETY: the session keeps the object alive.
    unsafe { &*owner_of(session.rt.as_raw()) }
        .faulted
        .store(true, Ordering::Release);
    let (input, output) = session.block();
    assert!(bit_identical(&input, &output), "sound passes through");
    wait_state(&data.state, |state| {
        state.fault.is_some() && !state.processing
    });
}

#[test]
fn settings_another_program_holds_at_lock_time_play_once_it_lets_go() {
    let data = data();
    write_settings(&data.settings, true, -6.0);
    let _lock = hold_lock(&data.lock);
    let scanner = hold_lock(&data.settings);
    let mut session = Session::open(&CLSID_ENDPOINT, &data.device);
    session.block();
    drop(scanner);
    wait_state(&data.state, |state| state.processing);
}

#[test]
fn the_dll_stays_loaded_until_the_last_worker_has_ended() {
    let data = data();
    let session = ManuallyDrop::new(Session::open(&CLSID_ENDPOINT, &data.device));
    wait_state(&data.state, |state| state.locked);
    // SAFETY: the session is never dropped, so each interface is released here, once. The object
    // goes away without an unlock, and its worker reports the unlock as the last thing it does.
    unsafe {
        let (cfg, rt) = (ptr::read(&session.cfg), ptr::read(&session.rt));
        drop(cfg);
        let released = std::thread::spawn({
            let rt = rt.into_raw().addr();
            move || drop(IAudioProcessingObjectRT::from_raw(rt as *mut c_void))
        });
        while DllCanUnloadNow() != S_OK {
            std::hint::spin_loop();
        }
        let state = parse_state(&fs::read(&data.state).expect("state")).expect("state");
        assert!(!state.locked, "the DLL may unload while its worker runs");
        released.join().expect("release");
    }
}

#[test]
fn effect_runs_in_process() {
    let Data {
        device,
        settings,
        lock: lock_path,
        state: state_path,
        ..
    } = &data();

    // No settings file: sound passes through bit for bit.
    let mut session = Session::open(&CLSID_ENDPOINT, device);
    for _ in 0..3 {
        let (input, output) = session.block();
        assert!(
            bit_identical(&input, &output),
            "no settings: output must equal input"
        );
    }
    drop(session);

    // Settings with -6 dB EQ preamp while the app holds its lock: about -6.02 dB after the fade.
    write_settings(settings, true, -6.0);
    let lock = hold_lock(lock_path);
    let mut session = Session::open(&CLSID_ENDPOINT, device);
    let (input, output) = session.run_for(Duration::from_millis(1500));
    let gain = level_db(&output) - level_db(&input);
    assert!(
        (gain + 6.02).abs() < 0.1,
        "preamp -6 dB: measured {gain:.3} dB"
    );
    wait_state(state_path, |state| {
        state.locked
            && state.processing
            && state.settings == SettingsStatus::Accepted
            && state.sample_rate == Some(RATE)
            && state.channels == Some(2)
            && state.block_frames == Some(MAX_FRAMES)
    });

    // A measurement writes the same settings with process off: the effect reports stopped processing.
    write_settings(settings, false, -6.0);
    wait_state(state_path, |state| !state.processing);
    write_settings(settings, true, -6.0);
    wait_state(state_path, |state| state.processing);

    // App closed (lock released): back to bit-identical within 1 s.
    drop(lock);
    let deadline = Instant::now() + Duration::from_secs(1);
    loop {
        let (input, output) = session.block();
        if bit_identical(&input, &output) {
            break;
        }
        assert!(
            Instant::now() < deadline,
            "output not bit-identical 1 s after the app closed"
        );
        sleep(Duration::from_millis(10));
    }
    wait_state(state_path, |state| !state.processing);
    drop(session);
    wait_state(state_path, |state| !state.locked && !state.processing);

    // Stream and mode hosts never process, even while the app runs.
    let lock = hold_lock(lock_path);
    for clsid in [CLSID_STREAM, CLSID_MODE] {
        let mut session = Session::open(&clsid, device);
        for _ in 0..3 {
            let (input, output) = session.block();
            assert!(
                bit_identical(&input, &output),
                "host {clsid:?}: output must equal input"
            );
        }
    }
    drop(lock);
}
