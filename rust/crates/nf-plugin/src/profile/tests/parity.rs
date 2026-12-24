//! The plug-in against the desktop app: both play the same documents, exactly
//! as the app writes them, and must sound the same at the same level.

use super::*;
use crate::processor::{MonitorProcessor, MonitorSettings};
use nf_live::{build_live_chain, LiveParams, Route, LIVE_PARAMS_VERSION};
use nf_target::{TargetParams, TargetShape};

const RATE: u32 = 48_000;
/// Long enough for the slowest filter here to ring out.
const FRAMES: usize = 32_768;
const BLOCK: usize = 512;

/// One click, and silence after it.
fn click() -> Vec<f32> {
    let mut samples = vec![0.0; FRAMES];
    samples[0] = 0.1;
    samples
}

/// Level of what a click became, in dB against the click, on a log grid from
/// 20 Hz to 20 kHz.
fn response_db(output: &[f32]) -> Vec<(f64, f64)> {
    (0..=120)
        .map(|step| {
            let hz = 20.0 * 1_000.0_f64.powf(f64::from(step) / 120.0);
            let turn = std::f64::consts::TAU * hz / f64::from(RATE);
            let (mut re, mut im) = (0.0, 0.0);
            for (frame, sample) in output.iter().enumerate() {
                let (sin, cos) = (turn * frame as f64).sin_cos();
                re += f64::from(*sample) * cos;
                im += f64::from(*sample) * sin;
            }
            (hz, 20.0 * (re.hypot(im) / 0.1).log10())
        })
        .collect()
}

/// What the desktop app plays on an output with `profile` as its correction and
/// `target` as its Target, as `correction_commands/sounds.rs` sets its chain up.
fn desktop(profile: &Profile, target: &TargetRef) -> [Vec<f32>; 2] {
    let (channel_delay_ms, target) = match &profile.correction {
        Correction::Room(room) => (
            [room.channel_delay_ms.left, room.channel_delay_ms.right],
            Vec::new(),
        ),
        _ => ([0.0; 2], target.filters().to_vec()),
    };
    let params = LiveParams {
        version: LIVE_PARAMS_VERSION,
        process: true,
        correction: CorrectionSettings::from_profile(profile).expect("correction"),
        night: None,
        channel_delay_ms,
        bypassed: false,
        compare: false,
        auto_headroom: profile.safety.auto_gain,
        target,
        eq: GlobalEq::default(),
        compare_offset_db: 0.0,
        check: None,
        limiter_ceiling_dbfs: profile.safety.limiter_ceiling_dbfs,
        route: Route::default(),
    };
    let (mut chain, _publisher) = build_live_chain(&params, RATE).expect("chain");
    chain.prepare(f64::from(RATE), BLOCK);
    let input: Vec<f32> = click().into_iter().flat_map(|s| [s, s]).collect();
    let mut output = vec![0.0; input.len()];
    for (input, output) in input.chunks(BLOCK * 2).zip(output.chunks_mut(BLOCK * 2)) {
        chain.process(input, output, input.len() / 2);
    }
    [0, 1].map(|channel| output.iter().skip(channel).step_by(2).copied().collect())
}

/// What the plug-in plays when it follows the app through its files.
fn plugin(profile: &Profile, target: &TargetRef) -> [Vec<f32>; 2] {
    let temp = TempDir::new();
    write_profile(temp.path(), profile);
    let pointer = json!({ "id": profile.id, "target": target });
    fs::write(temp.path().join(ACTIVE_FILE), pointer.to_string()).expect("write active");
    let banks = ProfileRuntime::new(ProfileSelection {
        mode: ProfileMode::FollowActiveDesktop,
        profile_id: None,
    })
    .refresh(RATE, "{}", Some(temp.path()))
    .expect("the profile loads");
    let mut processor = MonitorProcessor::new(RATE);
    // As a host starts it: activate, reset, process.
    processor.set_banks(banks);
    processor.reset();
    let (mut left, mut right) = (click(), click());
    processor.process_block(&mut left, &mut right, &MonitorSettings::default());
    [left, right]
}

fn assert_same_sound(profile: &Profile, target: &TargetRef) {
    let (desktop, plugin) = (desktop(profile, target), plugin(profile, target));
    for (channel, (desktop, plugin)) in desktop.iter().zip(&plugin).enumerate() {
        let worst = response_db(desktop)
            .into_iter()
            .zip(response_db(plugin))
            .map(|((hz, desktop), (_, plugin))| (hz, desktop, plugin))
            .max_by(|a, b| (a.1 - a.2).abs().total_cmp(&(b.1 - b.2).abs()))
            .expect("a grid");
        let (hz, desktop, plugin) = worst;
        assert!(
            (desktop - plugin).abs() < 0.05,
            "{}, channel {channel}: {hz:.0} Hz plays {desktop:.2} dB on the desktop and \
             {plugin:.2} dB in the plug-in",
            profile.name
        );
    }
}

fn band(kind: FilterKind, frequency_hz: f32, gain_db: f32, channel: Channel) -> ParametricBand {
    ParametricBand {
        kind,
        frequency_hz,
        gain_db,
        channel,
        ..parametric_band()
    }
}

/// The Target a user set in the app, as the app saves it.
fn app_target() -> TargetRef {
    TargetRef {
        preset: TargetPreset::Preference,
        params: Some(TargetParams {
            bass_db: 7.5,
            tilt_db_at_20k: -4.0,
            treble_db: 1.5,
        }),
        shape: Some(TargetShape { ear_gain_db: 4.0 }),
    }
}

/// `make_profile` in the app's `room_commands/persist.rs`: a room measured per
/// speaker, with the design's preamp stored a second time as headroom.
#[test]
fn a_room_profile_sounds_as_it_does_on_the_desktop() {
    let mut room = profile("room", "Room");
    room.correction = Correction::Room(nf_profile::RoomRef {
        channel_delay_ms: nf_profile::ChannelDelayMs {
            left: 0.35,
            right: 0.0,
        },
        profile_id: "room".to_string(),
        path: "room/room/profile.json".to_string(),
        sha256: "c".repeat(64),
        bands: vec![
            band(FilterKind::Peaking, 48.0, -8.5, Channel::Left),
            band(FilterKind::Peaking, 63.0, -6.0, Channel::Right),
            band(FilterKind::Peaking, 140.0, 4.0, Channel::Left),
            band(FilterKind::Peaking, 180.0, 3.5, Channel::Right),
            band(FilterKind::HighShelf, 6_000.0, -2.0, Channel::Left),
            band(FilterKind::HighShelf, 6_000.0, -1.5, Channel::Right),
        ],
        preamp_db: -4.0,
        target: None,
        saved_targets: Vec::new(),
    });
    room.eq.target.shape = Some(TargetShape { ear_gain_db: 0.0 });
    room.safety = Safety {
        headroom_db: 4.0,
        auto_gain: true,
        limiter_ceiling_dbfs: -0.3,
    };
    // The app's Target does not apply to a room, on either side.
    assert_same_sound(&room, &app_target());
}

/// `makeHeadphoneProfile` in the app's `profiles.ts`, with the Target of the
/// output that plays.
#[test]
fn an_imported_headphone_profile_sounds_as_it_does_on_the_desktop() {
    let mut parametric = profile("headphone-parametric", "Headphones · Parametric");
    parametric.correction = Correction::Headphone(nf_profile::HeadphoneCorrection {
        model_name: "Parametric".to_string(),
        source: "ParametricEQ.txt".to_string(),
        file_sha256: "d".repeat(64),
        kind: HeadphoneCorrectionKind::Parametric,
        bands: vec![
            band(FilterKind::LowShelf, 105.0, 5.5, Channel::Both),
            band(FilterKind::Peaking, 1_400.0, -3.0, Channel::Both),
            band(FilterKind::Peaking, 5_200.0, 4.5, Channel::Both),
        ],
        points: Vec::new(),
        preamp_db: -6.2,
    });
    let graphic = representative_graphic_profile("headphone-graphic");
    for mut imported in [parametric, graphic] {
        imported.eq.target = TargetRef {
            preset: TargetPreset::Flat,
            params: Some(TargetPreset::Flat.params()),
            shape: Some(TargetPreset::Flat.shape()),
        };
        imported.safety = Safety {
            headroom_db: 5.5,
            auto_gain: true,
            limiter_ceiling_dbfs: -0.3,
        };
        assert_same_sound(&imported, &app_target());
    }
}
