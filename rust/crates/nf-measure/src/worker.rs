//! Measurement worker thread: capture, deconvolution and analysis.

use super::frames;
use super::AnalysisSummary;
use super::CancelToken;
use super::CapturePlan;
use super::CaptureSink;
use super::HookGuard;
use super::MeasureError;
use super::MeasureStage;
use super::MeasureWarning;
use super::MeasurementBackend;
use super::MeasurementResult;
use super::ProgressEvent;
use super::SessionControl;
use super::SessionEvent;
use super::SpectrumPoint;
use super::TakeResult;
use super::DIRECT_SEARCH_S;
use super::DRIFT_WARN_PPM;
use super::IR_PRE_ROLL_S;
use super::IR_WINDOW_S;
use super::MIN_DIRECT_DBFS;
use crate::diagnostics::{assess, digital_silence, takes_disagree, MAX_NOISE_FLOOR_DBFS};
use crate::drift::{estimate_drift, find_peak};
use crate::ring::RingConsumer;
use nf_room::sweep::{Deconvolution, Sweep};
use nf_room::{analyze, IrAnalysis};
use std::sync::atomic::Ordering;
use std::sync::mpsc::Sender;
use std::sync::Arc;

/// What the measurement worker runs: the backend, the hook guard and the plan.
pub(super) struct WorkerJob {
    pub(super) backend: Box<dyn MeasurementBackend>,
    pub(super) guard: HookGuard,
    pub(super) plan: CapturePlan,
    pub(super) sweep: Sweep,
}

/// The worker's links to the capture thread and to the session.
pub(super) struct WorkerLinks {
    pub(super) sink: Arc<CaptureSink>,
    pub(super) consumer: RingConsumer,
    pub(super) control: Arc<SessionControl>,
    pub(super) sender: Sender<SessionEvent>,
}

pub(super) fn run_worker(job: WorkerJob, links: WorkerLinks) {
    let WorkerJob {
        mut backend,
        mut guard,
        plan,
        sweep,
    } = job;
    let WorkerLinks {
        sink,
        consumer,
        control,
        sender,
    } = links;
    let cancel = CancelToken {
        control: Arc::clone(&control),
    };
    let outcome = capture_and_analyze(
        backend.as_mut(),
        &plan,
        &sweep,
        &sink,
        &consumer,
        &cancel,
        &sender,
    );
    backend.stop();
    guard.restore();
    control.finished.store(true, Ordering::SeqCst);
    let terminal = match outcome {
        Ok(result) => SessionEvent::Done(result),
        Err(error) => SessionEvent::Error(error),
    };
    let _ = sender.send(terminal);
}

pub(super) fn capture_and_analyze(
    backend: &mut dyn MeasurementBackend,
    plan: &CapturePlan,
    sweep: &Sweep,
    sink: &Arc<CaptureSink>,
    consumer: &RingConsumer,
    cancel: &CancelToken,
    sender: &Sender<SessionEvent>,
) -> Result<MeasurementResult, MeasureError> {
    backend.start(plan, Arc::clone(sink))?;
    let total_frames = plan.total_frames;
    let mut last_progress = 0_usize;
    let mut monitor = |sink: &CaptureSink| {
        let recorded = sink.frames().min(total_frames);
        if recorded == last_progress {
            let _ = sender.send(SessionEvent::Level(sink.level()));
        } else {
            last_progress = recorded;
            let fraction = recorded as f32 / total_frames.max(1) as f32;
            let _ = sender.send(SessionEvent::Progress(ProgressEvent::new(
                MeasureStage::Recording,
                fraction,
                recorded,
                total_frames,
            )));
            let _ = sender.send(SessionEvent::Level(sink.level()));
        }
    };
    backend.wait(cancel, &mut monitor)?;
    if cancel.is_cancelled() {
        return Err(MeasureError::Cancelled);
    }
    if sink.overflowed() {
        return Err(MeasureError::RingOverflow);
    }
    let interleaved = consumer.drain();
    let stride = plan.record_channels;
    let available = interleaved.len() / stride;
    if available < total_frames {
        return Err(MeasureError::CaptureTooShort {
            recorded: available,
            expected: total_frames,
        });
    }
    let interleaved = &interleaved[..total_frames * stride];
    let mut mic = Vec::with_capacity(total_frames);
    let mut loopback = if stride == 2 {
        Some(Vec::with_capacity(total_frames))
    } else {
        None
    };
    for frame in interleaved.chunks_exact(stride) {
        mic.push(frame[0]);
        if let Some(reference) = loopback.as_mut() {
            reference.push(frame[1]);
        }
    }
    let diagnostics = assess(&mic, plan.pre_roll_frames);

    if cancel.is_cancelled() {
        return Err(MeasureError::Cancelled);
    }
    let _ = sender.send(SessionEvent::Progress(ProgressEvent::new(
        MeasureStage::Deconvolving,
        0.55,
        total_frames,
        total_frames,
    )));
    let mic_f64: Vec<f64> = mic.iter().map(|sample| f64::from(*sample)).collect();
    let deconvolution = sweep.deconvolve(&mic_f64)?;
    if cut_by_delay(plan, &deconvolution) {
        return Err(MeasureError::OutputLate);
    }
    let aligned = deconvolution.aligned();

    let reference_peaks = loopback
        .as_ref()
        .map(|reference| {
            let samples: Vec<f64> = reference.iter().map(|sample| f64::from(*sample)).collect();
            sweep
                .deconvolve(&samples)
                .map(|reference| reference_peaks(plan, reference.aligned()))
        })
        .transpose()?
        .unwrap_or_default();
    let drift = if plan.loopback_channel.is_some() {
        let mut found = reference_peaks
            .iter()
            .enumerate()
            .filter_map(|(index, peak)| peak.map(|peak| (index, peak)));
        match (found.next(), found.next_back()) {
            (Some((first_index, first)), Some((last_index, last))) if last_index > first_index => {
                estimate_drift(
                    first,
                    plan.sweep_starts[first_index] as f64,
                    last,
                    plan.sweep_starts[last_index] as f64,
                    plan.sample_rate,
                )
            }
            _ => None,
        }
    } else {
        None
    };

    let _ = sender.send(SessionEvent::Progress(ProgressEvent::new(
        MeasureStage::Analyzing,
        0.75,
        total_frames,
        total_frames,
    )));
    let mut takes = Vec::with_capacity(plan.sweep_starts.len());
    for (index, start) in plan.sweep_starts.iter().enumerate() {
        if cancel.is_cancelled() {
            return Err(MeasureError::Cancelled);
        }
        let search_start = *start;
        let search_end = (start + frames(DIRECT_SEARCH_S, plan.sample_rate)).min(aligned.len());
        let Some((_, refined, peak)) = find_peak(aligned, search_start, search_end) else {
            return Err(MeasureError::NoSignal);
        };
        if peak < 1.0e-7 {
            return Err(MeasureError::NoSignal);
        }
        let direct_delay = refined.max(0.0);
        let ir_start =
            (direct_delay - frames(IR_PRE_ROLL_S, plan.sample_rate) as f64).max(0.0) as usize;
        let ir_len = frames(IR_WINDOW_S, plan.sample_rate)
            .min(aligned.len().saturating_sub(ir_start))
            .min(available.saturating_sub(ir_start));
        if ir_len < 64 {
            return Err(MeasureError::NoSignal);
        }
        let ir_f64 = &aligned[ir_start..ir_start + ir_len];
        let ir: Vec<f32> = ir_f64.iter().map(|sample| *sample as f32).collect();
        let analysis = summarize(analyze(ir_f64, plan.sample_rate)?);
        let loopback_delay_samples = reference_peaks
            .get(index)
            .copied()
            .flatten()
            .map(|peak| peak - *start as f64);
        takes.push(TakeResult {
            index: index as u16,
            ir,
            direct_delay_samples: direct_delay - *start as f64,
            ir_offset_samples: ir_start,
            analysis,
            loopback_delay_samples,
        });
    }

    let mut warnings = Vec::new();
    if diagnostics.clipped || sink.level().clipped {
        warnings.push(MeasureWarning::Clipped);
    }
    if diagnostics.too_quiet
        || takes
            .iter()
            .all(|take| take.analysis.peak_db < f64::from(MIN_DIRECT_DBFS))
    {
        warnings.push(MeasureWarning::TooQuiet);
    }
    if diagnostics
        .noise_floor_dbfs
        .is_some_and(|level| level > MAX_NOISE_FLOOR_DBFS)
    {
        warnings.push(MeasureWarning::NoisyRoom);
    }
    if digital_silence(&mic[..plan.pre_roll_frames], plan.sample_rate) {
        warnings.push(MeasureWarning::ProcessedMic);
    }
    let irs: Vec<&[f32]> = takes.iter().map(|take| take.ir.as_slice()).collect();
    if takes_disagree(&irs, plan.sample_rate) {
        warnings.push(MeasureWarning::TakesDisagree);
    }
    if backend.input_is_processed() {
        warnings.push(MeasureWarning::ProcessedInput);
    }
    if plan.loopback_channel.is_some() && reference_peaks.iter().all(Option::is_none) {
        warnings.push(MeasureWarning::ReferenceMissing);
    }
    if drift.is_none() && plan.loopback_channel.is_none() && plan.input_uid != plan.output_uid {
        warnings.push(MeasureWarning::DriftWithoutReference);
        if looks_like_usb(&plan.input_uid) {
            warnings.push(MeasureWarning::UsbMicWithoutReference);
        }
    } else if drift.is_some_and(|drift| drift.ppm.abs() > DRIFT_WARN_PPM) {
        warnings.push(MeasureWarning::DriftTooHigh);
    }
    let _ = sender.send(SessionEvent::Progress(ProgressEvent::new(
        MeasureStage::Done,
        1.0,
        total_frames,
        total_frames,
    )));
    Ok(MeasurementResult {
        sample_rate: plan.sample_rate,
        takes,
        drift,
        diagnostics,
        warnings,
        recorded_input: mic,
        recorded_loopback: loopback,
    })
}

/// Whether the last sweep arrived so late that its end was not recorded: then
/// its arrival lies after the valid response, far above everything in it.
fn cut_by_delay(plan: &CapturePlan, deconvolution: &Deconvolution) -> bool {
    let samples = deconvolution.samples();
    let first = deconvolution.linear_offset();
    let valid = first + deconvolution.valid_len();
    let level = |start, end| find_peak(samples, start, end).map_or(0.0, |(_, _, peak)| peak);
    plan.sweep_starts
        .last()
        .is_some_and(|start| level(valid, samples.len()) > 2.0 * level(first + start, valid))
}

/// How far the sweep's arrival stands above the RMS of its search window: 20 dB.
/// The largest sample of plain noise reaches 13 dB, a sweep over 35 dB.
const CLEAR_REFERENCE: f64 = 10.0;

/// Where each sweep arrives in the loopback channel. `None` where the channel
/// holds no sweep, only the noise of an input without a cable.
pub(super) fn reference_peaks(plan: &CapturePlan, aligned: &[f64]) -> Vec<Option<f64>> {
    let search = frames(DIRECT_SEARCH_S, plan.sample_rate);
    plan.sweep_starts
        .iter()
        .map(|start| {
            let end = (start + search).min(aligned.len());
            let (_, refined, peak) = find_peak(aligned, *start, end)?;
            let power = aligned[*start..end].iter().map(|x| x * x).sum::<f64>();
            let rms = (power / (end - start) as f64).sqrt();
            (peak >= CLEAR_REFERENCE * rms).then_some(refined)
        })
        .collect()
}

pub(super) fn summarize(analysis: IrAnalysis) -> AnalysisSummary {
    let curve = analysis
        .magnitude
        .log_curve(20.0, 20_000.0, 128)
        .into_iter()
        .map(|(hz, db)| SpectrumPoint {
            hz: hz as f32,
            db: db as f32,
        })
        .collect();
    AnalysisSummary {
        peak_index: analysis.direct.peak_index,
        onset_index: analysis.direct.onset_index,
        delay_samples: analysis.direct.delay_samples,
        peak_amplitude: analysis.direct.peak_amplitude,
        peak_db: analysis.direct.peak_db,
        rt60_s: analysis.rt60.and_then(|value| value.rt60_s),
        t20_s: analysis.rt60.and_then(|value| value.t20_s),
        t30_s: analysis.rt60.and_then(|value| value.t30_s),
        snr_db: analysis.snr_db,
        magnitude: curve,
    }
}

/// A USB UID is not necessarily self-describing; Core Audio UIDs for USB
/// devices frequently contain "usb" or the manufacturer string. This is only
/// used to add an advisory warning, never to route audio.
pub(super) fn looks_like_usb(uid: &str) -> bool {
    let lowercase = uid.to_ascii_lowercase();
    lowercase.contains("usb") || lowercase.contains("umik")
}
