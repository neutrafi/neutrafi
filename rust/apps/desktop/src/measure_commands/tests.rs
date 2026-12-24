use super::hook::band_snr_dto;
use super::*;
use nf_measure::MeasureError;
use std::sync::Arc;

pub(crate) fn request() -> StartRequest {
    StartRequest {
        output_uid: "out".to_string(),
        output_channel: 1,
        output_route: None,
        input_uid: "in".to_string(),
        input_channel: 0,
        loopback_channel: Some(2),
        sample_rate: None,
        start_hz: Some(30.0),
        end_hz: Some(18_000.0),
        duration_s: Some(2.0),
        level_dbfs: Some(-24.0),
        repeats: Some(2),
        keep_live_processing: false,
        capture: None,
    }
}

#[test]
pub(super) fn start_request_maps_to_a_valid_measure_config() {
    let config = request().into_config().expect("config");
    assert_eq!(config.sample_rate, 48_000);
    assert_eq!(config.sweep_spec.sample_rate, 48_000);
    assert!((config.sweep_spec.start_hz - 30.0).abs() < 1e-9);
    assert!((config.sweep_spec.duration_s - 2.0).abs() < 1e-9);
    assert_eq!(config.loopback_channel, Some(2));
    assert_eq!(config.repeats, 2);
    assert!((config.level_dbfs + 24.0).abs() < 1e-6);
}

#[test]
pub(super) fn start_request_rejects_invalid_sweep_and_channels() {
    let mut bad = request();
    bad.duration_s = Some(0.0);
    assert!(bad.into_config().is_err());
    let mut bad = request();
    bad.loopback_channel = Some(0);
    assert!(bad.into_config().is_err());
    let mut bad = request();
    bad.output_uid.clear();
    assert!(bad.into_config().is_err());
}

#[test]
pub(super) fn level_check_request_maps_to_a_valid_config() {
    let config = LevelCheckRequest {
        output_uid: "out".to_string(),
        output_channel: 0,
        input_uid: "in".to_string(),
        input_channel: 0,
        sample_rate: Some(44_100),
        level_dbfs: Some(-18.0),
        burst_s: Some(2.0),
    }
    .into_config()
    .expect("config");
    assert_eq!(config.sample_rate, 44_100);
    assert!((config.level_dbfs + 18.0).abs() < 1e-6);
}

#[test]
pub(super) fn band_snr_dto_reports_a_clean_take() {
    let mut ir = vec![0.0_f32; 96_000];
    ir[480] = 1.0;
    let dto = band_snr_dto(&ir, 48_000).expect("band snr");
    assert!(dto.passes && !dto.bass_fails);
    assert!(band_snr_dto(&ir[..2_000], 48_000).is_none());
}

/// Speakers and a loopback cable on one interface. Each stream starts with its
/// own latency; the sound then travels `acoustic` more samples to the mic.
struct Interface {
    latency: usize,
    acoustic: usize,
    plan: Option<nf_measure::CapturePlan>,
    sink: Option<Arc<nf_measure::CaptureSink>>,
}

impl nf_measure::MeasurementBackend for Interface {
    fn start(
        &mut self,
        plan: &nf_measure::CapturePlan,
        sink: Arc<nf_measure::CaptureSink>,
    ) -> Result<(), MeasureError> {
        self.plan = Some(plan.clone());
        self.sink = Some(sink);
        Ok(())
    }

    fn wait(
        &mut self,
        _cancel: &nf_measure::CancelToken,
        _monitor: &mut dyn FnMut(&nf_measure::CaptureSink),
    ) -> Result<(), MeasureError> {
        let (plan, sink) = (self.plan.as_ref().unwrap(), self.sink.as_ref().unwrap());
        let played = |frame: usize, delay: usize| {
            let index = frame.checked_sub(delay);
            index
                .and_then(|index| plan.playback.get(index))
                .copied()
                .unwrap_or(0.0)
        };
        for frame in 0..plan.total_frames {
            let mic = 0.5 * played(frame, self.latency + self.acoustic);
            let loopback = played(frame, self.latency);
            sink.push_interleaved(&[mic, loopback][..plan.record_channels]);
        }
        Ok(())
    }

    fn stop(&mut self) {}
}

/// Measure one speaker through `Interface` and return the stored arrival.
fn stored_arrival_ms(channel: &str, latency: usize, acoustic: usize, cable: bool) -> Option<f64> {
    let config = StartRequest {
        loopback_channel: cable.then_some(1),
        ..request()
    }
    .into_config()
    .expect("config");
    let backend = Interface {
        latency,
        acoustic,
        plan: None,
        sink: None,
    };
    let options = nf_measure::SessionOptions::new().with_backend(Box::new(backend));
    let result = nf_measure::MeasurementSession::start_with(config, options)
        .expect("start")
        .wait()
        .expect("measurement");
    let target = CaptureTargetRequest {
        survey_id: "survey".to_string(),
        point_id: "p0".to_string(),
        label: None,
        channel: channel.to_string(),
    };
    let store = crate::capture_store::CaptureStore::new();
    hook::store_capture(&result, Some(&target), &store, Default::default())
        .expect("store")
        .expect("capture")
        .direct_delay_ms
}

#[test]
fn the_loopback_cable_gives_the_arrival_time_of_each_speaker() {
    // 3 ms and 5 ms of travel, whatever latency each stream started with.
    let left = stored_arrival_ms("left", 700, 144, true).expect("left arrival");
    let right = stored_arrival_ms("right", 2_300, 240, true).expect("right arrival");
    assert!((left - 3.0).abs() < 0.03, "{left}");
    assert!((right - 5.0).abs() < 0.03, "{right}");
    // Without the cable the latency is unknown, so there is no arrival to report.
    assert_eq!(stored_arrival_ms("left", 700, 144, false), None);
}

/// The locating clicks, which play again once the pause for a sweep is dropped.
struct Clicks(Arc<std::sync::atomic::AtomicBool>);

impl Drop for Clicks {
    fn drop(&mut self) {
        self.0.store(true, std::sync::atomic::Ordering::SeqCst);
    }
}

#[test]
fn the_page_hears_of_the_end_only_when_the_next_sweep_can_start() {
    let _turn = TEST_TURN.lock().unwrap_or_else(|error| error.into_inner());
    let job = LevelJob::begin().expect("begin");
    let clicking = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let mut heard = false;
    hook::settle(job, Clicks(clicking.clone()), || {
        heard = true;
        assert!(!measuring(), "the old job still counts as busy");
        assert!(
            clicking.load(std::sync::atomic::Ordering::SeqCst),
            "the clicks would restart over the next sweep"
        );
    });
    assert!(heard);
}

#[test]
fn stop_works_while_the_clicks_are_still_being_stopped() {
    let _turn = TEST_TURN.lock().unwrap_or_else(|error| error.into_inner());
    let begun = begin_session(request().into_config().expect("config"), || {
        let answer = measure_cancel().expect("cancel");
        assert!(answer.cancelled, "Stop finds no sweep to stop");
        let interface = Interface {
            latency: 0,
            acoustic: 0,
            plan: None,
            sink: None,
        };
        Ok((SessionOptions::new().with_backend(Box::new(interface)), ()))
    });
    assert_eq!(begun.err().expect("no sweep").code, "measure.cancelled");
    assert!(!measuring());
}

/// Level of a tone at `hz` after the live chain, in dB.
fn chain_gain_db(chain: &mut nf_live::LiveChain, hz: f64) -> f64 {
    let rms = |samples: &[f32]| {
        let sum: f64 = samples
            .iter()
            .map(|sample| f64::from(*sample).powi(2))
            .sum();
        (sum / samples.len() as f64).sqrt()
    };
    let input: Vec<f32> = (0..48_000)
        .flat_map(|n| {
            let phase = std::f64::consts::TAU * hz * f64::from(n) / 48_000.0;
            [(0.1 * phase.sin()) as f32; 2]
        })
        .collect();
    let mut output = vec![0.0; input.len()];
    for (input, output) in input.chunks(960).zip(output.chunks_mut(960)) {
        chain.process(input, output, input.len() / 2);
    }
    let settled = input.len() / 2;
    20.0 * (rms(&output[settled..]) / rms(&input[settled..])).log10()
}

#[test]
fn a_check_hears_the_correction_without_eq_and_night() {
    let control = std::sync::Mutex::new(crate::correction_commands::CorrectionControl::default());
    let mut eq = nf_eq::GlobalEq::default();
    eq.graphic.bands_db[..4].fill(6.0);
    let chain_with = |eq: &nf_eq::GlobalEq, night: f64, volume: f32| {
        let mut control = control.lock().expect("lock");
        control
            .apply_profile(&crate::correction_commands::tests::night_room_profile(
                night,
            ))
            .expect("profile");
        control.set_night_volume(volume);
        control.set_eq(eq.clone());
        let mut chain = nf_live::LiveChain::new(control.prepare_session(48_000).expect("session"));
        chain.prepare(48_000.0, 480);
        chain
    };
    let bass_over_treble =
        |chain: &mut nf_live::LiveChain| chain_gain_db(chain, 40.0) - chain_gain_db(chain, 1_000.0);
    let flat = nf_eq::GlobalEq::default();
    let correction = bass_over_treble(&mut chain_with(&flat, 0.0, 1.0));
    for (name, eq, night, volume) in [("EQ", &eq, 0.0, 1.0), ("Night", &flat, 1.0, 0.1)] {
        let mut chain = chain_with(eq, night, volume);
        assert!(
            bass_over_treble(&mut chain) - correction > 3.0,
            "{name} lifts the bass"
        );
        hook::set_extras(&control, Some(flat.clone()), 1.0);
        let left = bass_over_treble(&mut chain) - correction;
        assert!(
            left.abs() < 0.05,
            "the check still hears {left:.2} dB of {name}"
        );
        hook::set_extras(&control, None, volume);
        assert!(
            bass_over_treble(&mut chain) - correction > 3.0,
            "{name} is back after the check"
        );
    }
}

#[test]
fn nothing_is_measured_while_a_group_plays() {
    assert!(hook::group_obstacle(None).is_ok());
    let error = hook::group_obstacle(Some("studio".into())).unwrap_err();
    assert_eq!(error.code, "measure.group_plays");
    assert!(error.message.contains("Stop it on the Outputs page"));
}

#[test]
fn a_check_is_refused_when_the_sweep_would_not_play_through_the_correction() {
    let mut control = crate::correction_commands::CorrectionControl::default();
    control.set_enabled(true).expect("on");
    assert_eq!(hook::check_obstacle(true, false, &control), None);
    let refused = |running, faulted, control: &_| {
        hook::check_obstacle(running, faulted, control).expect("refused")
    };
    assert!(refused(false, false, &control).contains("Start system audio"));
    assert!(refused(true, true, &control).contains("Restart it"));
    control.set_bypass(true);
    assert!(refused(true, false, &control).contains("bypassed"));
    control.set_enabled(false).expect("off");
    assert!(refused(true, false, &control).contains("off"));
}
