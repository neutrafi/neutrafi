//! Temporary Check stage: control side and Tauri commands.
//!
//! The Check tab's listening overrides (mono, solo, a level offset and a
//! playback-device emulation) play in their own stage after Tone and before
//! the safety clip (`live_chain::CheckStage`):
//!
//! ```text
//! check_get    -> current override and whether a live session plays it
//! check_set    -> validate, compile off the audio thread, publish
//! check_clear  -> back to the plain path
//! ```
//!
//! Overrides are never saved. They live only in memory and start empty on
//! every launch. They end when the live session stops
//! (`CorrectionControl::clear_session`), when the main window closes and when
//! the default output changes ([`end`]); the UI also clears them when the
//! Check tab or one of its screens closes. Every change emits `check://changed`.
//!
//! The hand-off mirrors the tone stage: the control thread builds a complete
//! `EqEngine` for the emulation and publishes it with the mix matrix and gain
//! as one [`CheckPacket`] through the lock-free triple buffer. The audio side
//! swaps it in without allocating; the engine it swaps out is dropped here.

use crate::{AppState, CommandError};
use nf_apo::ApoError;
use nf_correction::{triple_buffer, Consumer, Producer};
use nf_eq::headroom::{composite_peak, headroom_gain_db};
use nf_eq::{
    response_frequencies, EqEngine, FilterKind, GlobalEq, ParametricBand, MAX_PREAMP_DB,
    MIN_PREAMP_DB,
};
use serde::{Deserialize, Serialize};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use tauri::{AppHandle, Emitter, Listener, Manager, State, Window, WindowEvent};

/// Tauri event emitted after every Check change.
pub const CHECK_EVENT: &str = "check://changed";
/// Tauri event emitted when an override ends outside the Check tab, so the
/// tab returns to its overview instead of showing a check that no longer plays.
pub const CHECK_ENDED_EVENT: &str = "check://ended";
/// Same name as `device_commands::DEVICE_EVENT`.
const DEVICE_EVENT: &str = "device://changed";

/// Quietest level offset the Check stage accepts, in dB.
pub const MIN_CHECK_OFFSET_DB: f32 = -40.0;
/// Loudest level offset, in dB. Any boost is bounded by the safety clip.
pub const MAX_CHECK_OFFSET_DB: f32 = 6.0;
/// Correction cap for an emulation: its filters plus the automatic level
/// match never boost any frequency past +6 dB, and the match never cuts more
/// than 12 dB.
const MAX_BOOST_DB: f32 = 6.0;
const MAX_CUT_DB: f32 = 12.0;
/// A filter list is a few lines; anything bigger is not one.
const MAX_FILE_BYTES: usize = 64 * 1024;
const FALLBACK_RATE: u32 = 48_000;

/// Channel routing of the Check stage.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum CheckMix {
    #[default]
    Stereo,
    /// (L + R) / 2 on both channels.
    Mono,
    /// Left channel only, right silent.
    Left,
    /// Right channel only, left silent.
    Right,
}

/// The playback system to emulate.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum CheckDevice {
    /// One of [`BUILT_IN_DEVICES`], by id.
    BuiltIn { id: String },
    /// Equalizer APO filter text the user chose. Kept only in memory.
    File { name: String, text: String },
}

/// The override the Check tab asks for.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CheckSettings {
    #[serde(default)]
    pub mix: CheckMix,
    /// Level offset in dB, [`MIN_CHECK_OFFSET_DB`]..=[`MAX_CHECK_OFFSET_DB`].
    #[serde(default)]
    pub offset_db: f32,
    #[serde(default)]
    pub device: Option<CheckDevice>,
}

impl CheckSettings {
    /// True when the override changes what is heard.
    pub fn is_active(&self) -> bool {
        self.mix != CheckMix::Stereo || self.offset_db != 0.0 || self.device.is_some()
    }
}

/// UI view of the Check stage.
#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CheckSnapshot {
    pub settings: CheckSettings,
    pub active: bool,
    /// True while a live session plays the Check stage.
    pub live: bool,
    /// Automatic level match applied to the emulation, in dB (0 without one).
    pub match_db: f32,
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
    /// Linear gain after the filters: offset, level match and the engine's
    /// own headroom given back.
    pub gain: f32,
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
        }
    }
}

/// A Neutrafi-authored parametric approximation of a playback system. These
/// are generic shapes written for this product, not measurements of any
/// device.
pub struct BuiltInDevice {
    pub id: &'static str,
    /// Stereo width: 1 keeps the image, 0 is mono.
    pub width: f32,
    /// `(kind, frequency Hz, gain dB, Q)`.
    pub bands: &'static [(FilterKind, f32, f32, f32)],
}

use FilterKind::{HighPass as HP, HighShelf as HS, LowPass as LP, LowShelf as LS, Peaking as PK};

/// Ids match `TRANSLATION_DEVICES` in `ui/src/lib/check.ts`.
pub const BUILT_IN_DEVICES: [BuiltInDevice; 7] = [
    BuiltInDevice {
        id: "laptop",
        width: 1.0,
        bands: &[
            (HP, 180.0, 0.0, 0.71),
            (PK, 2_500.0, 3.0, 1.2),
            (HS, 9_000.0, -4.0, 0.71),
        ],
    },
    BuiltInDevice {
        id: "phone",
        width: 0.1,
        bands: &[
            (HP, 450.0, 0.0, 0.71),
            (HP, 500.0, 0.0, 1.0),
            (PK, 2_000.0, 4.0, 1.0),
            (LP, 8_000.0, 0.0, 0.71),
            (LP, 7_000.0, 0.0, 1.0),
        ],
    },
    BuiltInDevice {
        id: "earbuds",
        width: 1.0,
        bands: &[
            (LS, 90.0, 4.0, 0.71),
            (PK, 3_200.0, 5.0, 1.2),
            (HS, 10_000.0, -3.0, 0.71),
        ],
    },
    BuiltInDevice {
        id: "car",
        width: 1.0,
        bands: &[
            (PK, 80.0, 6.0, 0.9),
            (PK, 250.0, -3.0, 1.2),
            (PK, 3_000.0, 2.0, 1.0),
            (HS, 8_000.0, -4.0, 0.71),
        ],
    },
    BuiltInDevice {
        id: "club",
        width: 1.0,
        bands: &[
            (HP, 28.0, 0.0, 0.71),
            (LS, 70.0, 8.0, 0.6),
            (PK, 400.0, -3.0, 0.9),
            (HS, 8_000.0, -4.0, 0.71),
        ],
    },
    BuiltInDevice {
        id: "tv",
        width: 0.4,
        bands: &[
            (HP, 120.0, 0.0, 0.71),
            (PK, 400.0, -2.0, 1.0),
            (PK, 3_000.0, 3.0, 1.0),
            (LP, 14_000.0, 0.0, 0.71),
        ],
    },
    BuiltInDevice {
        id: "cube",
        width: 1.0,
        bands: &[
            (HP, 150.0, 0.0, 0.71),
            (HP, 180.0, 0.0, 1.0),
            (PK, 1_200.0, 4.0, 0.8),
            (LP, 6_000.0, 0.0, 0.71),
            (LP, 7_000.0, 0.0, 1.0),
        ],
    },
];

impl BuiltInDevice {
    fn curve(&self) -> GlobalEq {
        let mut eq = GlobalEq::default();
        eq.parametric.bands = self
            .bands
            .iter()
            .map(|&(kind, frequency_hz, gain_db, q)| ParametricBand {
                kind,
                frequency_hz,
                gain_db,
                q,
                ..ParametricBand::default()
            })
            .collect();
        eq
    }
}

/// Everything the audio thread needs, compiled from [`CheckSettings`].
#[derive(Clone, Debug, PartialEq)]
struct Compiled {
    /// Emulation curve with its headroom preamp, built into an engine per publish.
    curve: Option<GlobalEq>,
    rate: u32,
    matrix: [f32; 4],
    gain: f32,
    match_db: f32,
}

impl Default for Compiled {
    fn default() -> Self {
        Self {
            curve: None,
            rate: 0,
            matrix: CheckPacket::IDENTITY,
            gain: 1.0,
            match_db: 0.0,
        }
    }
}

fn db_to_gain(db: f32) -> f32 {
    10.0_f32.powf(db / 20.0)
}

fn file_error(error: ApoError) -> CommandError {
    match error {
        ApoError::Line { line, message } => CommandError {
            code: "check.file".to_string(),
            message,
            line: Some(line),
        },
        other => CommandError::new("check.file", other.to_string()),
    }
}

fn compile(settings: &CheckSettings, rate: u32) -> Result<Compiled, CommandError> {
    let offset_db = settings.offset_db;
    if !offset_db.is_finite() || !(MIN_CHECK_OFFSET_DB..=MAX_CHECK_OFFSET_DB).contains(&offset_db) {
        return Err(CommandError::new(
            "check.offset",
            format!(
                "The level offset must be between {MIN_CHECK_OFFSET_DB} and +{MAX_CHECK_OFFSET_DB} dB."
            ),
        ));
    }
    let (curve, width) = match &settings.device {
        None => (None, 1.0),
        Some(CheckDevice::BuiltIn { id }) => {
            let device = BUILT_IN_DEVICES
                .iter()
                .find(|device| device.id == id)
                .ok_or_else(|| {
                    CommandError::new("check.device", format!("Unknown device `{id}`."))
                })?;
            (Some(device.curve()), device.width)
        }
        Some(CheckDevice::File { text, .. }) => {
            if text.len() > MAX_FILE_BYTES {
                return Err(CommandError::new(
                    "check.file",
                    "That file is too large for an Equalizer APO filter list.",
                ));
            }
            (Some(nf_apo::parse(text).map_err(file_error)?), 1.0)
        }
    };
    let matrix = match settings.mix {
        CheckMix::Stereo => {
            let (same, other) = ((1.0 + width) / 2.0, (1.0 - width) / 2.0);
            [same, other, other, same]
        }
        CheckMix::Mono => [0.5; 4],
        CheckMix::Left => [1.0, 0.0, 0.0, 0.0],
        CheckMix::Right => [0.0, 0.0, 0.0, 1.0],
    };
    let mut gain_db = offset_db;
    let mut match_db = 0.0;
    let curve = match curve {
        None => None,
        Some(mut eq) => {
            let engine = EqEngine::new(rate, 2, eq.clone())
                .map_err(|error| CommandError::new("check.device", error.to_string()))?;
            let response = |channel: usize, hz: f32| engine.channel_response_db(channel, hz);
            // Level match on the average response where every device plays,
            // as far as the boost cap allows: a thin device plays quieter
            // rather than with a peak past +6 dB.
            let grid = response_frequencies(100.0, 10_000.0, 64);
            let mean = grid
                .iter()
                .map(|hz| (response(0, *hz) + response(1, *hz)) / 2.0)
                .sum::<f32>()
                / grid.len() as f32;
            let (peak_db, _) = composite_peak(rate, response);
            match_db = (-mean)
                .min(MAX_BOOST_DB - peak_db)
                .clamp(-MAX_CUT_DB, MAX_BOOST_DB);
            // Headroom inside the engine so its own clip never engages before
            // the match gain; the gain after the filters gives it back.
            let preamp_db =
                (eq.preamp_db + headroom_gain_db(peak_db)).clamp(MIN_PREAMP_DB, MAX_PREAMP_DB);
            gain_db += match_db + (eq.preamp_db - preamp_db);
            eq.preamp_db = preamp_db;
            Some(eq)
        }
    };
    Ok(Compiled {
        curve,
        rate,
        matrix,
        gain: db_to_gain(gain_db),
        match_db,
    })
}

/// Control-thread state of the Check stage, owned by `CorrectionControl` so
/// it shares the live session's lifetime.
#[derive(Default)]
pub struct CheckControl {
    settings: CheckSettings,
    compiled: Compiled,
    seq: u64,
    /// Rate the session was prepared at; the live rate wins once known.
    session_rate: u32,
    live_rate: Option<Arc<AtomicU32>>,
    producer: Option<Producer<CheckPacket>>,
}

impl CheckControl {
    pub fn snapshot(&self) -> CheckSnapshot {
        CheckSnapshot {
            settings: self.settings.clone(),
            active: self.settings.is_active(),
            live: self.producer.is_some(),
            match_db: self.compiled.match_db,
        }
    }

    /// Validate, compile and publish a new override. On error nothing changes.
    pub fn set(&mut self, settings: CheckSettings) -> Result<CheckSnapshot, CommandError> {
        let compiled = compile(&settings, self.rate())?;
        self.adopt(settings, compiled);
        self.publish();
        Ok(self.snapshot())
    }

    /// Back to the plain path.
    pub fn clear(&mut self) -> CheckSnapshot {
        self.adopt(CheckSettings::default(), Compiled::default());
        self.publish();
        self.snapshot()
    }

    /// Clear an active override; `None` when nothing was changed.
    pub fn end(&mut self) -> Option<CheckSnapshot> {
        self.settings.is_active().then(|| self.clear())
    }

    /// Attach to a new live session and return its audio-thread side. An
    /// override set while stopped is compiled at the session rate.
    // macOS live sessions call this; the unit tests drive it on every platform.
    #[cfg_attr(not(target_os = "macos"), allow(dead_code))]
    pub fn attach(&mut self, sample_rate: u32, live_rate: Arc<AtomicU32>) -> Consumer<CheckPacket> {
        self.session_rate = sample_rate;
        self.live_rate = Some(live_rate);
        match compile(&self.settings, sample_rate) {
            Ok(compiled) => self.adopt(self.settings.clone(), compiled),
            Err(_) => self.adopt(CheckSettings::default(), Compiled::default()),
        }
        let (producer, consumer) = triple_buffer(self.packet());
        self.producer = Some(producer);
        consumer
    }

    /// The session stopped: the override ends with it.
    // macOS live sessions call this; the unit tests drive it on every platform.
    #[cfg_attr(not(target_os = "macos"), allow(dead_code))]
    pub fn detach(&mut self) {
        self.producer = None;
        self.live_rate = None;
        self.adopt(CheckSettings::default(), Compiled::default());
    }

    fn rate(&self) -> u32 {
        let live = self
            .live_rate
            .as_ref()
            .map_or(0, |rate| rate.load(Ordering::Acquire));
        [live, self.session_rate, FALLBACK_RATE]
            .into_iter()
            .find(|rate| *rate != 0)
            .unwrap_or(FALLBACK_RATE)
    }

    /// Store a compiled override. Only a new emulation bumps `seq`, so an
    /// offset drag never makes the audio thread fade the filters out and in.
    fn adopt(&mut self, settings: CheckSettings, compiled: Compiled) {
        if compiled.curve != self.compiled.curve || compiled.rate != self.compiled.rate {
            self.seq += 1;
        }
        self.settings = settings;
        self.compiled = compiled;
    }

    fn packet(&self) -> CheckPacket {
        let engine = self.compiled.curve.as_ref().and_then(|curve| {
            EqEngine::new(self.compiled.rate, 2, curve.clone())
                .ok()
                .map(Box::new)
        });
        CheckPacket {
            seq: self.seq,
            engine,
            matrix: self.compiled.matrix,
            gain: self.compiled.gain,
        }
    }

    /// Hand the current packet to the audio thread. Every packet carries its
    /// engine, so the newest slot is always complete; the value handed back is
    /// an engine the audio thread retired, dropped here.
    fn publish(&mut self) {
        if self.producer.is_none() {
            return;
        }
        let packet = self.packet();
        if let Some(producer) = self.producer.as_mut() {
            drop(producer.write(packet));
        }
    }
}

fn with_check<T>(
    state: &State<'_, AppState>,
    action: impl FnOnce(&mut CheckControl) -> Result<T, CommandError>,
) -> Result<T, CommandError> {
    let mut control = state
        .correction
        .lock()
        .map_err(|_| CommandError::internal("correction state lock poisoned"))?;
    action(&mut control.check)
}

#[tauri::command]
pub fn check_get(state: State<'_, AppState>) -> Result<CheckSnapshot, CommandError> {
    with_check(&state, |check| Ok(check.snapshot()))
}

#[tauri::command]
pub fn check_set(
    settings: CheckSettings,
    state: State<'_, AppState>,
    app: AppHandle,
) -> Result<CheckSnapshot, CommandError> {
    let snapshot = with_check(&state, |check| check.set(settings))?;
    let _ = app.emit(CHECK_EVENT, &snapshot);
    Ok(snapshot)
}

#[tauri::command]
pub fn check_clear(
    state: State<'_, AppState>,
    app: AppHandle,
) -> Result<CheckSnapshot, CommandError> {
    let snapshot = with_check(&state, |check| Ok(check.clear()))?;
    let _ = app.emit(CHECK_EVENT, &snapshot);
    Ok(snapshot)
}

/// End any override from outside the Check tab (window closed, output
/// switched), so the user is never left hearing an emulation.
pub fn end(app: &AppHandle) {
    let state = app.state::<AppState>();
    // A poisoned lock still clears: hearing an emulation is the worse outcome.
    let mut control = state
        .correction
        .lock()
        .unwrap_or_else(PoisonError::into_inner);
    let Some(snapshot) = control.check.end() else {
        return;
    };
    drop(control);
    let _ = app.emit(CHECK_EVENT, &snapshot);
    let _ = app.emit(CHECK_ENDED_EVENT, ());
}

/// Closing the main window (it hides to the tray) ends the override.
pub fn on_window_event(window: &Window, event: &WindowEvent) {
    if window.label() == "main" && matches!(event, WindowEvent::CloseRequested { .. }) {
        end(window.app_handle());
    }
}

/// End the override whenever the default output changes, from the app or
/// from the system.
pub fn watch_output(app: &AppHandle) {
    if let Err(error) = crate::device_commands::devices_watch_start(app.clone()) {
        tracing::warn!("Check cannot follow output changes: {}", error.message);
    }
    let last = Mutex::new(default_output());
    let handle = app.clone();
    // The output is compared on every device event: the watcher coalesces a
    // burst into its last kind, so a `defaultOutput` can hide behind `devices`.
    app.listen_any(DEVICE_EVENT, move |_| {
        if output_switched(&last, default_output()) {
            end(&handle);
        }
    });
}

/// A read error counts as no output, so it ends the override (the safe side).
fn default_output() -> Option<String> {
    crate::device_commands::service()
        .backend()
        .default_output_uid()
        .ok()
        .flatten()
}

/// Remember `now` and report whether it differs from the last output seen.
fn output_switched(last: &Mutex<Option<String>>, now: Option<String>) -> bool {
    let mut last = last.lock().unwrap_or_else(PoisonError::into_inner);
    if *last == now {
        return false;
    }
    *last = now;
    true
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::correction_commands::CorrectionControl;

    fn built_in(id: &str) -> CheckSettings {
        CheckSettings {
            device: Some(CheckDevice::BuiltIn { id: id.to_string() }),
            ..CheckSettings::default()
        }
    }

    fn attached() -> (CheckControl, Consumer<CheckPacket>) {
        let mut check = CheckControl::default();
        let consumer = check.attach(48_000, Arc::new(AtomicU32::new(0)));
        (check, consumer)
    }

    #[test]
    fn built_in_ids_match_the_ui_list() {
        let ids: Vec<_> = BUILT_IN_DEVICES.iter().map(|device| device.id).collect();
        assert_eq!(
            ids,
            ["laptop", "phone", "earbuds", "car", "club", "tv", "cube"]
        );
    }

    #[test]
    fn every_built_in_compiles_with_a_bounded_match_at_common_rates() {
        for rate in [44_100, 48_000, 96_000] {
            for device in &BUILT_IN_DEVICES {
                let compiled = compile(&built_in(device.id), rate).expect(device.id);
                assert!(
                    (-MAX_CUT_DB..=MAX_BOOST_DB).contains(&compiled.match_db),
                    "{}",
                    device.id
                );
                assert!(compiled.gain.is_finite() && compiled.gain > 0.0);
                let curve = compiled.curve.expect("curve");
                assert!(
                    curve.preamp_db <= 0.0,
                    "{}: preamp only attenuates",
                    device.id
                );
                // Net response: filters (with their headroom) plus the gain after them.
                let engine = EqEngine::new(rate, 2, curve).expect("engine");
                let (peak_db, _) =
                    composite_peak(rate, |channel, hz| engine.channel_response_db(channel, hz));
                let net_db = peak_db + 20.0 * compiled.gain.log10();
                assert!(net_db <= MAX_BOOST_DB + 0.01, "{}: {net_db} dB", device.id);
            }
        }
    }

    #[test]
    fn set_publishes_and_clear_returns_to_identity() {
        let (mut check, mut consumer) = attached();
        assert!(!check.snapshot().active);
        assert!(check.snapshot().live);

        let snapshot = check
            .set(CheckSettings {
                mix: CheckMix::Mono,
                offset_db: -6.0,
                device: None,
            })
            .expect("mono");
        assert!(snapshot.active);
        let packet = consumer.read();
        assert_eq!(packet.matrix, [0.5; 4]);
        assert!((packet.gain - db_to_gain(-6.0)).abs() < 1e-6);
        assert!(packet.engine.is_none());

        let cleared = check.clear();
        assert!(!cleared.active);
        assert_eq!(cleared.settings, CheckSettings::default());
        let packet = consumer.read();
        assert_eq!(packet.matrix, CheckPacket::IDENTITY);
        assert_eq!(packet.gain, 1.0);
    }

    #[test]
    fn solo_routes_one_channel_and_a_device_carries_its_engine() {
        let (mut check, mut consumer) = attached();
        check
            .set(CheckSettings {
                mix: CheckMix::Left,
                ..built_in("phone")
            })
            .expect("phone");
        let packet = consumer.read();
        assert_eq!(packet.matrix, [1.0, 0.0, 0.0, 0.0]);
        assert_eq!(
            packet.engine.as_ref().map(|e| e.sample_rate()),
            Some(48_000.0)
        );
        assert!(
            check.snapshot().match_db > 0.0,
            "a thin device is matched up"
        );
    }

    #[test]
    fn only_a_new_emulation_bumps_the_sequence() {
        let (mut check, mut consumer) = attached();
        check.set(built_in("car")).expect("car");
        let seq = consumer.read().seq;
        check
            .set(CheckSettings {
                offset_db: -3.0,
                ..built_in("car")
            })
            .expect("offset");
        assert_eq!(consumer.read().seq, seq, "offset alone keeps the engine");
        check.set(built_in("tv")).expect("tv");
        assert_ne!(consumer.read().seq, seq);
    }

    #[test]
    fn invalid_requests_are_rejected_and_change_nothing() {
        let (mut check, _consumer) = attached();
        check.set(built_in("laptop")).expect("laptop");
        let before = check.snapshot();

        let unknown = check.set(built_in("nope")).unwrap_err();
        assert_eq!(unknown.code, "check.device");
        for offset_db in [f32::NAN, 7.0, -41.0] {
            let error = check
                .set(CheckSettings {
                    offset_db,
                    ..CheckSettings::default()
                })
                .unwrap_err();
            assert_eq!(error.code, "check.offset");
        }
        let file = check
            .set(CheckSettings {
                device: Some(CheckDevice::File {
                    name: "bad.txt".to_string(),
                    text: "Preamp: -3 dB\nConvolution: room.wav\n".to_string(),
                }),
                ..CheckSettings::default()
            })
            .unwrap_err();
        assert_eq!((file.code.as_str(), file.line), ("check.file", Some(2)));
        assert_eq!(check.snapshot().settings, before.settings);
    }

    #[test]
    fn a_user_file_is_parsed_with_the_apo_importer() {
        let (mut check, mut consumer) = attached();
        let snapshot = check
            .set(CheckSettings {
                device: Some(CheckDevice::File {
                    name: "speaker.txt".to_string(),
                    text: "Preamp: -2 dB\nFilter 1: ON PK Fc 1000 Hz Gain 6 dB Q 1\n".to_string(),
                }),
                ..CheckSettings::default()
            })
            .expect("file");
        assert!(snapshot.active);
        let engine = consumer.read().engine.as_ref().expect("engine");
        assert_eq!(engine.settings().parametric.bands.len(), 1);
    }

    #[test]
    fn stopping_the_session_clears_the_override() {
        let mut control = CorrectionControl::default();
        let _runtime = control.prepare_session(48_000).expect("session");
        control.check.set(built_in("club")).expect("club");
        assert!(control.check.snapshot().active);
        control.clear_session();
        let snapshot = control.check.snapshot();
        assert!(!snapshot.active && !snapshot.live);
        assert_eq!(snapshot.settings, CheckSettings::default());
    }

    #[test]
    fn end_clears_an_active_override_and_reports_nothing_when_idle() {
        let (mut check, mut consumer) = attached();
        assert!(check.end().is_none(), "idle: no event");
        check.set(built_in("tv")).expect("tv");
        let ended = check.end().expect("ended");
        assert!(!ended.active && ended.live);
        let packet = consumer.read();
        assert!(packet.engine.is_none());
        assert_eq!(packet.matrix, CheckPacket::IDENTITY);
        assert_eq!(packet.gain, 1.0);
    }

    #[test]
    fn only_a_new_default_output_counts_as_a_switch() {
        let last = Mutex::new(Some("speakers".to_string()));
        assert!(!output_switched(&last, Some("speakers".to_string())));
        assert!(output_switched(&last, Some("headphones".to_string())));
        assert!(!output_switched(&last, Some("headphones".to_string())));
        assert!(output_switched(&last, None), "a lost output ends it too");
    }

    #[test]
    fn an_override_set_while_stopped_plays_once_a_session_starts() {
        let mut control = CorrectionControl::default();
        let snapshot = control
            .check
            .set(CheckSettings {
                mix: CheckMix::Right,
                ..CheckSettings::default()
            })
            .expect("solo");
        assert!(snapshot.active && !snapshot.live);
        let mut runtime = control.prepare_session(44_100).expect("session");
        assert_eq!(runtime.check.read().matrix, [0.0, 0.0, 0.0, 1.0]);
        assert!(control.check.snapshot().live);
    }

    #[test]
    fn check_settings_round_trip_the_ui_shape() {
        let json = r#"{"mix":"left","offsetDb":-6,"device":{"kind":"builtIn","id":"phone"}}"#;
        let settings: CheckSettings = serde_json::from_str(json).expect("parse");
        assert_eq!(settings.mix, CheckMix::Left);
        assert_eq!(
            settings.device,
            Some(CheckDevice::BuiltIn {
                id: "phone".to_string()
            })
        );
        let empty: CheckSettings = serde_json::from_str("{}").expect("defaults");
        assert!(!empty.is_active());
    }
}
