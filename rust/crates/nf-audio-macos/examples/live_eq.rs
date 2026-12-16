#[cfg(target_os = "macos")]
use nf_audio_macos::{MacAudioSession, StereoProcessor};
#[cfg(target_os = "macos")]
use nf_eq::{EqEngine, FilterKind, GlobalEq, ParametricBand};
#[cfg(target_os = "macos")]
use std::sync::atomic::{AtomicU32, Ordering};
#[cfg(target_os = "macos")]
use std::sync::Arc;

#[cfg(target_os = "macos")]
struct EqProcessor {
    engine: Option<EqEngine>,
    scratch: Vec<f32>,
    in_peak: Arc<AtomicU32>,
    out_peak: Arc<AtomicU32>,
    callbacks: Arc<AtomicU32>,
}

#[cfg(target_os = "macos")]
impl StereoProcessor for EqProcessor {
    fn prepare(&mut self, sample_rate: f64, max_frames: usize) {
        let mut eq = GlobalEq::default();
        eq.parametric.bands.push(ParametricBand {
            enabled: true,
            kind: FilterKind::Peaking,
            frequency_hz: 1_000.0,
            gain_db: 6.0,
            q: 1.0,
            channel: nf_eq::Channel::Both,
        });
        self.engine = EqEngine::new(sample_rate.round() as u32, 2, eq).ok();
        self.scratch = vec![0.0; max_frames * 2];
    }

    fn process(&mut self, input: &[f32], output: &mut [f32], frames: usize) {
        let count = frames * 2;
        if self.scratch.len() < count {
            output[..count].copy_from_slice(&input[..count]);
            return;
        }
        self.callbacks.fetch_add(1, Ordering::Relaxed);
        let mut peak = 0.0_f32;
        for value in &input[..count] {
            peak = peak.max(value.abs());
        }
        self.in_peak.fetch_max(peak.to_bits(), Ordering::Relaxed);
        self.scratch[..count].copy_from_slice(&input[..count]);
        if let Some(engine) = self.engine.as_mut() {
            let _ = engine.process_interleaved(&mut self.scratch[..count]);
        }
        let mut out_peak = 0.0_f32;
        for value in &self.scratch[..count] {
            out_peak = out_peak.max(value.abs());
        }
        self.out_peak
            .fetch_max(out_peak.to_bits(), Ordering::Relaxed);
        output[..count].copy_from_slice(&self.scratch[..count]);
    }
}

#[cfg(target_os = "macos")]
fn main() {
    let in_peak = Arc::new(AtomicU32::new(0));
    let out_peak = Arc::new(AtomicU32::new(0));
    let callbacks = Arc::new(AtomicU32::new(0));
    let processor = EqProcessor {
        engine: None,
        scratch: Vec::new(),
        in_peak: in_peak.clone(),
        out_peak: out_peak.clone(),
        callbacks: callbacks.clone(),
    };
    match MacAudioSession::start(Box::new(processor)) {
        Ok(session) => {
            println!("live: {:?}", session.info());
            std::thread::sleep(std::time::Duration::from_secs(3));
            println!(
                "callbacks={} input_peak={:.4} output_peak={:.4}",
                callbacks.load(Ordering::Relaxed),
                f32::from_bits(in_peak.load(Ordering::Relaxed)),
                f32::from_bits(out_peak.load(Ordering::Relaxed))
            );
            session.stop();
        }
        Err(error) => {
            eprintln!("live start failed: {error}");
            std::process::exit(1);
        }
    }
}

#[cfg(not(target_os = "macos"))]
fn main() {}
