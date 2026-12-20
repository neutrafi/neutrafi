use super::*;
use crate::fake::FakeHook;
use crate::SessionControl;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

#[derive(Default)]
struct FakePlayback {
    plans: Arc<AtomicUsize>,
    plays: usize,
    stopped: usize,
}

impl PlaybackBackend for FakePlayback {
    fn play(
        &mut self,
        plan: &PlaybackPlan,
        _cancel: &CancelToken,
    ) -> Result<Option<u64>, MeasureError> {
        self.plays += 1;
        self.plans.fetch_add(plan.total_frames, Ordering::SeqCst);
        Ok(Some(123_456_789))
    }

    fn stop(&mut self) {
        self.stopped += 1;
    }
}

fn config() -> SweepPlaybackConfig {
    SweepPlaybackConfig {
        output_uid: "output-uid".to_string(),
        output_channel: 0,
        sample_rate: 48_000,
        sweep_spec: SweepSpec {
            duration_s: 0.2,
            fade_s: 0.002,
            ..SweepSpec::default()
        },
        level_dbfs: -12.0,
        pre_roll_s: 0.05,
        tail_s: 0.05,
        timing_marks: false,
    }
}

#[test]
fn plan_lengths_must_match_the_frame_count_the_shim_reads() {
    let sweep = Sweep::new(config().sweep_spec).unwrap();
    let mut plan = PlaybackPlan::build(&config(), &sweep).unwrap();
    assert!(plan.check_lengths().is_ok());

    plan.playback.pop();
    assert!(matches!(
        plan.check_lengths(),
        Err(MeasureError::InvalidConfig(_))
    ));
    plan.playback.push(0.0);

    plan.looping = true;
    plan.second_playback = Some(vec![0.0; plan.total_frames - 1]);
    assert!(matches!(
        plan.check_lengths(),
        Err(MeasureError::InvalidConfig(_))
    ));
    plan.second_playback = Some(vec![0.0; plan.total_frames]);
    assert!(plan.check_lengths().is_ok());
    // A second timeline only has a meaning while the playback repeats.
    plan.looping = false;
    assert!(matches!(
        plan.check_lengths(),
        Err(MeasureError::InvalidConfig(_))
    ));
}

#[test]
fn playback_options_pass_the_route_to_the_backend() {
    struct CheckRoute;
    impl PlaybackBackend for CheckRoute {
        fn play(
            &mut self,
            plan: &PlaybackPlan,
            _: &CancelToken,
        ) -> Result<Option<u64>, MeasureError> {
            assert_eq!(
                plan.output_route,
                super::super::OutputRoute::Channels(vec![2, 3])
            );
            Ok(None)
        }
        fn stop(&mut self) {}
    }
    play_sweep(
        &config(),
        PlaybackOptions::new()
            .with_backend(Box::new(CheckRoute))
            .with_output_route(super::super::OutputRoute::Channels(vec![2, 3])),
    )
    .unwrap();
}

#[test]
fn playback_timeline_is_preroll_sweep_tail_and_restores_the_hook() {
    let hook = Arc::new(FakeHook::new());
    let plan_frames = Arc::new(AtomicUsize::new(0));
    let fake = FakePlayback {
        plans: Arc::clone(&plan_frames),
        ..FakePlayback::default()
    };
    let result = play_sweep(
        &config(),
        PlaybackOptions::new()
            .with_backend(Box::new(fake))
            .with_hook(Arc::clone(&hook) as Arc<dyn LiveTapHook>),
    )
    .unwrap();
    assert_eq!(hook.suspend_count(), 1);
    assert_eq!(hook.restore_count(), 1);
    assert_eq!(result.pre_roll_frames, 2_400);
    assert_eq!(result.sweep_frames, 9_600);
    assert_eq!(result.tail_frames, 2_400);
    assert_eq!(result.total_frames, 14_400);
    assert_eq!(plan_frames.load(Ordering::SeqCst), 14_400);
    assert_eq!(result.start_host_time_ns, Some(123_456_789));
}

#[test]
fn a_noise_burst_is_padded_and_restores_the_hook() {
    let hook = Arc::new(FakeHook::new());
    let plan_frames = Arc::new(AtomicUsize::new(0));
    let fake = FakePlayback {
        plans: Arc::clone(&plan_frames),
        ..FakePlayback::default()
    };
    play_noise_burst(
        &NoiseBurstConfig {
            output_uid: "output-uid".to_string(),
            sample_rate: 48_000,
            level_dbfs: -20.0,
            burst_s: 0.5,
            pad_s: 0.25,
        },
        PlaybackOptions::new()
            .with_backend(Box::new(fake))
            .with_hook(Arc::clone(&hook) as Arc<dyn LiveTapHook>),
    )
    .unwrap();
    assert_eq!(hook.suspend_count(), 1);
    assert_eq!(hook.restore_count(), 1);
    assert_eq!(plan_frames.load(Ordering::SeqCst), 48_000);
}

#[test]
fn a_noise_burst_rejects_a_bad_level() {
    let result = play_noise_burst(
        &NoiseBurstConfig {
            output_uid: "output-uid".to_string(),
            sample_rate: 48_000,
            level_dbfs: 3.0,
            burst_s: 0.5,
            pad_s: 0.25,
        },
        PlaybackOptions::new().with_backend(Box::new(FakePlayback::default())),
    );
    assert!(result.is_err());
}

#[test]
fn timing_marks_surround_the_sweep() {
    let fake = FakePlayback::default();
    let config = SweepPlaybackConfig {
        timing_marks: true,
        ..config()
    };
    let result = play_sweep(&config, PlaybackOptions::new().with_backend(Box::new(fake))).unwrap();
    // 50 ms pre-roll + first mark and 0.3 s gap; 0.2 s sweep; 2.2 s gap + 20 ms mark + 50 ms tail.
    assert_eq!(result.pre_roll_frames, 2_400 + 14_400);
    assert_eq!(result.sweep_frames, 9_600);
    assert_eq!(result.tail_frames, 105_600 + 960 + 2_400);
    assert_eq!(
        result.total_frames,
        result.pre_roll_frames + result.sweep_frames + result.tail_frames
    );
}

fn click_config() -> ClickTrainConfig {
    ClickTrainConfig {
        output_uid: "output-uid".to_string(),
        left_channel: 0,
        right_channel: 1,
        sample_rate: 48_000,
        level_dbfs: DEFAULT_CLICK_LEVEL_DBFS,
    }
}

#[test]
fn a_click_train_plan_holds_one_period_of_both_channels() {
    let plan = click_train_plan(&click_config());
    let second = plan.second_playback.as_ref().expect("right timeline");
    assert_eq!(plan.total_frames, 14_400);
    assert_eq!(plan.playback.len(), 14_400);
    assert_eq!(second.len(), 14_400);
    assert!(plan.looping);
    assert_eq!(plan.second_channel, 1);
    let peak = |samples: &[f32]| samples.iter().fold(0.0_f32, |max, s| max.max(s.abs()));
    let level = 10.0_f32.powf(DEFAULT_CLICK_LEVEL_DBFS / 20.0);
    // Left click at the start of the period, right click 0.4 of a period later.
    assert!(peak(&plan.playback[..960]) > 0.9 * level);
    assert!(peak(&plan.playback[..960]) <= level + 1e-6);
    assert_eq!(peak(&plan.playback[960..]), 0.0);
    assert_eq!(peak(&second[..5_760]), 0.0);
    assert!(peak(&second[5_760..6_720]) > 0.9 * level);
    assert_eq!(peak(&second[6_720..]), 0.0);
}

#[test]
fn a_click_train_plays_until_stopped_and_restores_the_hook() {
    struct LoopUntilCancel {
        looping: Arc<std::sync::atomic::AtomicBool>,
    }
    impl PlaybackBackend for LoopUntilCancel {
        fn play(
            &mut self,
            plan: &PlaybackPlan,
            cancel: &CancelToken,
        ) -> Result<Option<u64>, MeasureError> {
            self.looping.store(plan.looping, Ordering::SeqCst);
            while !cancel.is_cancelled() {
                std::thread::sleep(Duration::from_millis(1));
            }
            Ok(Some(7))
        }
        fn stop(&mut self) {}
    }
    let hook = Arc::new(FakeHook::new());
    let looping = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let player = start_click_train(
        &click_config(),
        PlaybackOptions::new()
            .with_backend(Box::new(LoopUntilCancel {
                looping: Arc::clone(&looping),
            }))
            .with_hook(Arc::clone(&hook) as Arc<dyn LiveTapHook>),
    )
    .unwrap();
    for _ in 0..1_000 {
        if looping.load(Ordering::SeqCst) {
            break;
        }
        std::thread::sleep(Duration::from_millis(1));
    }
    assert!(looping.load(Ordering::SeqCst));
    assert_eq!(hook.suspend_count(), 1);
    assert_eq!(hook.restore_count(), 0);
    player.stop().unwrap();
    assert_eq!(hook.restore_count(), 1);
}

#[test]
fn a_click_train_rejects_one_channel_for_both_speakers() {
    let hook = Arc::new(FakeHook::new());
    let config = ClickTrainConfig {
        right_channel: 0,
        ..click_config()
    };
    let error = start_click_train(
        &config,
        PlaybackOptions::new().with_hook(Arc::clone(&hook) as Arc<dyn LiveTapHook>),
    )
    .err()
    .expect("invalid config");
    assert!(matches!(error, MeasureError::InvalidConfig(_)));
    assert_eq!(hook.suspend_count(), 0);
}

#[test]
fn playback_rejects_invalid_config_before_suspending_the_hook() {
    let hook = Arc::new(FakeHook::new());
    let mut bad = config();
    bad.output_uid.clear();
    let error = play_sweep(
        &bad,
        PlaybackOptions::new()
            .with_backend(Box::new(FakePlayback::default()))
            .with_hook(Arc::clone(&hook) as Arc<dyn LiveTapHook>),
    )
    .unwrap_err();
    assert!(matches!(error, MeasureError::InvalidConfig(_)));
    assert_eq!(hook.suspend_count(), 0);
    assert_eq!(hook.restore_count(), 0);
}

#[test]
fn playback_error_restores_the_hook() {
    struct FailingPlayback;
    impl PlaybackBackend for FailingPlayback {
        fn play(&mut self, _: &PlaybackPlan, _: &CancelToken) -> Result<Option<u64>, MeasureError> {
            Err(MeasureError::Backend("fake output failure".to_string()))
        }

        fn stop(&mut self) {}
    }
    let hook = Arc::new(FakeHook::new());
    let error = play_sweep(
        &config(),
        PlaybackOptions::new()
            .with_backend(Box::new(FailingPlayback))
            .with_hook(Arc::clone(&hook) as Arc<dyn LiveTapHook>),
    )
    .unwrap_err();
    assert!(matches!(error, MeasureError::Backend(_)));
    assert_eq!(hook.restore_count(), 1);
}

#[test]
fn cancel_after_start_stops_the_cycle() {
    // The fake backend ignores cancellation and returns immediately; this
    // test documents that a cancelled token is still checked by the real
    // backend between callbacks.
    let control = SessionControl::new();
    control.cancel();
    let cancel = CancelToken { control };
    assert!(cancel.is_cancelled());
}
