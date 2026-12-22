//! Pure computations shared by the desktop control side and any engine that
//! rebuilds the chain from [`crate::LiveParams`]: the Correction bank with its
//! Night shelves, and the whole-chain headroom of both branches.

use crate::{
    check_packet, db_to_gain, fit_emulation, sanitize_limiter_ceiling_dbfs, CheckPacket,
    CorrectionRuntime, EqPacket, LiveChain, LiveParams, SharedRoute,
};
use nf_correction::{
    chain_headroom, triple_buffer, with_compare_offset, ChainHeadroom, CorrectionBank,
    CorrectionSettings, CorrectionSource, CorrectionStage, Producer, NIGHT_STAGES,
};
use nf_eq::{EqEngine, GlobalEq, ParametricBand};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::Arc;

/// The Night shelves for `settings` at the user's Night `amount` and the
/// listening `night_volume`. Night only applies to a room correction.
pub fn night_bands_for(
    settings: &CorrectionSettings,
    night_amount: f32,
    night_volume: f32,
) -> Option<[ParametricBand; NIGHT_STAGES]> {
    if settings.source == CorrectionSource::Room {
        nf_correction::night_bands(night_amount, night_volume)
    } else {
        None
    }
}

/// Compile a Correction bank at `sample_rate` with the given Night shelves.
pub fn build_bank(
    sample_rate: u32,
    settings: &CorrectionSettings,
    night: Option<[ParametricBand; NIGHT_STAGES]>,
) -> Result<CorrectionBank, String> {
    CorrectionBank::from_settings_with_night(sample_rate, settings, night)
        .map_err(|error| error.to_string())
}

/// Headroom both branches play with: automatic when `auto_gain` is on and the
/// EQ engine exists, then the Listen-step compare offset folded in.
pub fn applied_headroom(
    bank: &CorrectionBank,
    engine: Option<&EqEngine>,
    auto_gain: bool,
    compare_offset_db: f32,
) -> ChainHeadroom {
    let applied = match (engine, auto_gain) {
        (Some(engine), true) => chain_headroom(bank, engine),
        _ => ChainHeadroom::default(),
    };
    with_compare_offset(applied, compare_offset_db)
}

/// The Check stage at `rate`: the emulation fitted for it, the matrix and the
/// linear gain. Fitting here, not on the producer, keeps the numbers the same
/// at every rate the chain runs at.
fn check_at_rate(
    params: &LiveParams,
    rate: u32,
) -> Result<(Option<GlobalEq>, [f32; 4], f32), String> {
    let Some(check) = &params.check else {
        return Ok((None, CheckPacket::IDENTITY, 1.0));
    };
    match &check.curve {
        None => Ok((None, check.matrix, db_to_gain(check.offset_db))),
        Some(curve) => {
            let fit = fit_emulation(curve.clone(), rate).map_err(|error| error.to_string())?;
            let gain = db_to_gain(check.offset_db + fit.gain_db);
            Ok((Some(fit.curve), check.matrix, gain))
        }
    }
}

/// The device curve the params carry, before the level match.
fn check_source(params: &LiveParams) -> Option<&GlobalEq> {
    params.check.as_ref().and_then(|check| check.curve.as_ref())
}

/// The Correction bank the params play at `sample_rate`, with channel delay.
fn params_bank(params: &LiveParams, sample_rate: u32) -> Result<CorrectionBank, String> {
    build_bank(sample_rate, &params.correction, params.night.clone())?
        .with_channel_delay_ms(params.channel_delay_ms)
        .map_err(str::to_string)
}

/// The target and the EQ the params play at `sample_rate`.
fn params_engine(params: &LiveParams, sample_rate: u32) -> Result<EqEngine, String> {
    EqEngine::with_target(sample_rate, 2, params.eq.clone(), params.target.clone())
        .map_err(|error| error.to_string())
}

/// The EQ preamp in dB (<= 0, in 0.1 dB steps) that keeps a full-scale sound at
/// full scale through everything `params` plays with the correction on, whatever
/// preamp the EQ has now. Control-thread only.
pub fn suggested_preamp_db(params: &LiveParams, sample_rate: u32) -> Result<f32, String> {
    let mut params = params.clone();
    params.correction.enabled = true;
    params.eq.preamp_db = 0.0;
    let bank = params_bank(&params, sample_rate)?;
    let engine = params_engine(&params, sample_rate)?;
    let headroom = chain_headroom(&bank, &engine).active_db;
    // The search adds a margin of a few thousandths; a 6 dB boost asks for 6 dB.
    Ok((((headroom + 0.01) * 10.0).floor() / 10.0).clamp(nf_eq::MIN_PREAMP_DB, 0.0))
}

/// Control-side handles of a chain built by [`build_live_chain`]. Publishing
/// allocates, so it runs on a control thread; the audio thread only adopts.
pub struct LiveChainPublisher {
    sample_rate: u32,
    bank: Producer<CorrectionBank>,
    eq: Producer<EqPacket>,
    check: Producer<CheckPacket>,
    bypassed: Arc<AtomicBool>,
    compare: Arc<AtomicBool>,
    limiter_ceiling_dbfs: Arc<AtomicU32>,
    process: Arc<AtomicBool>,
    route: Arc<SharedRoute>,
    eq_seq: u64,
    check_seq: u64,
    check_curve: Option<GlobalEq>,
}

impl LiveChainPublisher {
    /// Publish `params` to the running chain. Everything is computed before the
    /// first write, so params that fail to build publish nothing.
    pub fn publish(&mut self, params: &LiveParams) -> Result<(), String> {
        let rate = self.sample_rate;
        let bank = params_bank(params, rate)?;
        let engine = params_engine(params, rate)?;
        let headroom = applied_headroom(
            &bank,
            Some(&engine),
            params.auto_headroom,
            params.compare_offset_db,
        );
        let (curve, matrix, gain) = check_at_rate(params, rate)?;
        // Only a new emulation bumps the sequence, so a gain change never
        // makes the audio thread fade the filters out and in.
        let source = check_source(params);
        if self.check_curve.as_ref() != source {
            self.check_seq += 1;
            self.check_curve = source.cloned();
        }
        let check = check_packet(self.check_seq, curve.as_ref(), rate, matrix, gain);
        self.eq_seq += 1;
        let eq = EqPacket {
            seq: self.eq_seq,
            engine: Some(Box::new(engine)),
            headroom,
        };
        // The values the triple buffers hand back are retired engines and
        // banks; they are dropped here, on the control thread.
        let _ = self.bank.write(bank);
        self.compare.store(params.compare, Ordering::Relaxed);
        self.bypassed.store(params.bypassed, Ordering::Release);
        self.limiter_ceiling_dbfs.store(
            sanitize_limiter_ceiling_dbfs(params.limiter_ceiling_dbfs).to_bits(),
            Ordering::Relaxed,
        );
        self.route.set(params.route);
        self.process.store(params.process, Ordering::Relaxed);
        drop(self.eq.write(eq));
        drop(self.check.write(check));
        Ok(())
    }
}

/// Build a live chain that plays `params` at `sample_rate`, with the producer
/// side to publish later params. The chain is not prepared: call
/// `LiveChain::prepare` before the first block, as for any chain. Software
/// volume and mute are left to the system: the chain applies no level here.
pub fn build_live_chain(
    params: &LiveParams,
    sample_rate: u32,
) -> Result<(LiveChain, LiveChainPublisher), String> {
    let bank = params_bank(params, sample_rate)?;
    let engine = params_engine(params, sample_rate)?;
    let headroom = applied_headroom(
        &bank,
        Some(&engine),
        params.auto_headroom,
        params.compare_offset_db,
    );
    let (curve, matrix, gain) = check_at_rate(params, sample_rate)?;
    let (bank_producer, bank_consumer) = triple_buffer(bank);
    let (eq_producer, eq_consumer) = triple_buffer(EqPacket {
        seq: 0,
        engine: None,
        headroom,
    });
    let (check_producer, check_consumer) =
        triple_buffer(check_packet(0, curve.as_ref(), sample_rate, matrix, gain));
    let bypassed = Arc::new(AtomicBool::new(params.bypassed));
    let compare = Arc::new(AtomicBool::new(params.compare));
    let limiter_ceiling_dbfs = Arc::new(AtomicU32::new(
        sanitize_limiter_ceiling_dbfs(params.limiter_ceiling_dbfs).to_bits(),
    ));
    let route = Arc::new(SharedRoute::new(params.route));
    let runtime = CorrectionRuntime {
        stage: CorrectionStage::with_bank(bank),
        consumer: bank_consumer,
        bypassed: Arc::clone(&bypassed),
        compare: Arc::clone(&compare),
        eq: Box::new(engine),
        headroom,
        eq_consumer,
        live_rate: Arc::new(AtomicU32::new(0)),
        software_volume: Arc::new(AtomicU32::new(1.0_f32.to_bits())),
        software_muted: Arc::new(AtomicBool::new(false)),
        hardware_volume: Arc::new(AtomicBool::new(true)),
        hardware_mute: Arc::new(AtomicBool::new(true)),
        limiter_ceiling_dbfs: Arc::clone(&limiter_ceiling_dbfs),
        clip_blocks: Arc::new(AtomicU32::new(0)),
        new_output: Arc::new(AtomicBool::new(false)),
        check: check_consumer,
        route: Arc::clone(&route),
    };
    let chain = LiveChain::new(runtime);
    let process = chain.process_flag();
    process.store(params.process, Ordering::Relaxed);
    let publisher = LiveChainPublisher {
        sample_rate,
        bank: bank_producer,
        eq: eq_producer,
        check: check_producer,
        bypassed,
        compare,
        limiter_ceiling_dbfs,
        process,
        route,
        eq_seq: 0,
        check_seq: 0,
        check_curve: check_source(params).cloned(),
    };
    Ok((chain, publisher))
}
