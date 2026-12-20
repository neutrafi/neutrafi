use super::*;

#[test]
pub(super) fn published_eq_is_audible_at_the_session_rate() {
    let (mut control, mut chain) = setup(GlobalEq::default());
    let flat = sine_rms(&mut chain, 20);
    assert!(db(flat / (0.1 / 2.0_f32.sqrt())).abs() < 0.1);

    control.set_eq(peak_eq(6.0));
    let headroom = control.snapshot().headroom_db;
    let boosted = sine_rms(&mut chain, 60);
    // +6 dB peak, minus whatever automatic headroom the chain applied.
    let gain = db(boosted / flat);
    assert!(
        (gain - (6.0 + headroom)).abs() < 0.3,
        "gain {gain} dB, headroom {headroom} dB"
    );
}

#[test]
pub(super) fn eq_and_headroom_are_adopted_in_the_same_block() {
    let (mut control, mut chain) = setup(GlobalEq::default());
    control.set_eq(peak_eq(12.0));
    let snapshot = control.snapshot();
    let (headroom, preamp) = (snapshot.headroom_db, snapshot.preamp_db);
    assert!(headroom < -6.0);
    assert_eq!(chain.headroom(), ChainHeadroom::default());

    let seen_before = chain.seen_seq();
    let input = vec![0.0_f32; 1024];
    let mut output = vec![0.0_f32; 1024];
    chain.process(&input, &mut output, 512);
    assert_ne!(chain.seen_seq(), seen_before);
    assert_eq!(
        chain.headroom().active_db.min(chain.headroom().bypass_db) + preamp,
        headroom
    );
    assert_eq!(chain.eq().settings().parametric.bands[0].gain_db, 12.0);
}

#[test]
pub(super) fn edit_is_heard_when_core_audio_rate_differs_from_the_probe() {
    let mut control = CorrectionControl::default();
    control.set_eq(GlobalEq::default());
    let runtime = control.prepare_session(44_100).expect("session");
    let mut chain = LiveChain::new(runtime);
    chain.prepare(48_000.0, 512);
    assert_eq!(chain.eq().sample_rate(), 48_000.0);
    let flat = sine_rms(&mut chain, 20);

    control.set_eq(peak_eq(6.0));
    let headroom = control.snapshot().headroom_db;
    let boosted = sine_rms(&mut chain, 60);
    assert_eq!(chain.eq().sample_rate(), 48_000.0);
    assert_eq!(
        chain.headroom().active_db + control.snapshot().preamp_db,
        headroom
    );
    let gain = db(boosted / flat);
    assert!(
        (gain - (6.0 + headroom)).abs() < 0.3,
        "gain {gain} dB, headroom {headroom} dB"
    );
}

#[test]
pub(super) fn same_layout_update_keeps_filter_state() {
    let (mut control, mut chain) = setup(peak_eq(6.0));
    for i in 0..40 {
        sine_block(&mut chain, i);
    }
    let steady = sine_block(&mut chain, 40);
    // Identical EQ republished: with state carried over there is no
    // startup transient, so the first block matches steady state.
    control.set_eq(peak_eq(6.0));
    let after = sine_block(&mut chain, 41);
    assert!(db(after / steady).abs() < 0.1, "{}", db(after / steady));
    assert_eq!(chain.eq().stage_count(), 1);
}

#[test]
pub(super) fn eq_layout_change_crossfades_without_a_step() {
    let (mut control, mut chain) = setup(GlobalEq::default());
    let mut frame = 0;
    for _ in 0..10 {
        render_step(&mut chain, &mut frame);
    }
    let before = render_step(&mut chain, &mut frame);

    let mut eq = GlobalEq::default();
    eq.parametric.bands = vec![
        ParametricBand {
            enabled: true,
            kind: FilterKind::Peaking,
            frequency_hz: 120.0,
            gain_db: 6.0,
            q: 1.0,
            channel: Channel::Both,
        },
        ParametricBand {
            enabled: true,
            kind: FilterKind::Peaking,
            frequency_hz: 5_000.0,
            gain_db: -6.0,
            q: 3.0,
            channel: Channel::Right,
        },
    ];
    control.set_eq(eq);
    let mut transition = 0.0_f32;
    for _ in 0..3 {
        transition = transition.max(render_step(&mut chain, &mut frame));
    }
    for _ in 0..10 {
        render_step(&mut chain, &mut frame);
    }
    let after = render_step(&mut chain, &mut frame);
    let normal = before.max(after);
    assert!(
        transition <= normal * 1.1 + 1.0e-5,
        "EQ layout change stepped {transition}, normal step {normal}"
    );
}
