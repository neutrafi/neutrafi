use super::*;

#[test]
pub(super) fn live_chain_limiter_follows_the_shared_ceiling() {
    let mut control = CorrectionControl::default();
    let ceiling = control.limiter_ceiling_flag();
    let runtime = control.prepare_session(RATE).expect("session");
    let mut chain = LiveChain::new(runtime);
    chain.prepare(f64::from(RATE), 512);
    assert_eq!(
        f32::from_bits(ceiling.load(Ordering::Relaxed)),
        DEFAULT_LIMITER_CEILING_DBFS
    );
    ceiling.store((-6.0_f32).to_bits(), Ordering::Relaxed);
    let mut output = vec![0.0_f32; 1024];
    for _ in 0..4 {
        chain.process(&vec![1.0_f32; 1024], &mut output, 512);
    }
    let limit = limiter_ceiling_gain(-6.0);
    assert!(output
        .iter()
        .all(|sample| sample.is_finite() && sample.abs() <= limit + 1e-6));
    assert!(output.iter().any(|sample| sample.abs() > limit * 0.9));
}

#[test]
pub(super) fn latency_reports_correction_delay_and_limiter_lookahead() {
    assert_eq!(chain_latency_samples(44_100.0, 0), 66);
    assert_eq!(chain_latency_samples(44_100.0, 24), 24 + 66);
    assert_eq!(chain_latency_samples(48_000.0, 0), 72);
    assert_eq!(chain_latency_samples(48_000.0, 24), 24 + 72);

    let (mut control, mut chain) = setup(GlobalEq::default());
    assert_eq!(chain.latency_samples(), 66);
    control.set_channel_delay([1.0, 0.0]).expect("delay");
    let input = vec![0.0_f32; 1024];
    let mut output = vec![0.0_f32; 1024];
    chain.process(&input, &mut output, 512);
    assert_eq!(chain.latency_samples(), 24 + 66);
}
