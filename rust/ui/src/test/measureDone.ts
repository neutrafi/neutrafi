import type { MeasureDone, MeasureStartRequest } from '@/lib/measureApi'

/** What a finished sweep reports for `request`. */
export function doneFor(request: MeasureStartRequest, clipped = false): MeasureDone {
  const target = request.capture!
  const handle = `${target.surveyId}/${target.pointId}/${target.channel}`
  return {
    jobId: 'verify',
    sampleRate: 48_000,
    takes: [],
    capture: {
      handle,
      surveyId: target.surveyId,
      pointId: target.pointId,
      channel: target.channel,
      label: target.label ?? 'Seat',
      sampleRate: 48_000,
      samples: 48_000,
      peakDb: -3,
      levelDb: -18,
      snrDb: 40,
      rt60S: 0.3,
      directDelayMs: 3,
      clipped,
      driftPpm: null,
      driftWarning: null,
      preview: [],
    },
    driftPpm: null,
    driftSamples: null,
    driftSpanSeconds: null,
    noiseFloorDbfs: -60,
    peakDbfs: -3,
    clipped: false,
    tooQuiet: false,
    warnings: [],
  }
}
