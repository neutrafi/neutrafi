import type { ResponsePoint } from '@/types'
import { DEFAULT_TARGET_VALUES, targetResponseDb } from '@/lib/target'
import type { TargetValues } from '@/lib/target'
import { clamp } from '@/lib/survey/draft'
import type {
  AnalysisResult,
  CorrectionDesign,
  SurveyDraft,
  SurveySpotCurve,
  VerificationOutcome,
  VerificationResult,
} from '@/lib/survey'

const SURVEY_FREQUENCIES: ReadonlyArray<number> = Array.from({ length: 48 }, (_, index) =>
  Number((20 * 1000 ** (index / 47)).toFixed(2)),
)

function roomDeviation(hz: number, side = 0): number {
  const log = Math.log2(hz)
  const sideTilt = side === 0 ? 0.35 : side > 0 ? -0.5 : 0.7
  return (
    4.8 * Math.exp(-((log - Math.log2(70)) ** 2) / 2.1) -
    2.1 * Math.exp(-((log - Math.log2(420)) ** 2) / 1.6) +
    1.4 * Math.exp(-((log - Math.log2(2600)) ** 2) / 2.4) +
    sideTilt * Math.sin(log * 1.7)
  )
}

export function mockRoomCurve(
  kind:
    'measured-left' | 'measured-right' | 'average' | 'target' | 'corrected' | 'before' | 'after',
  values: TargetValues = DEFAULT_TARGET_VALUES,
): ResponsePoint[] {
  return SURVEY_FREQUENCIES.map((hz) => {
    const target = targetResponseDb(hz, values)
    const left = target + roomDeviation(hz, -1)
    const right = target + roomDeviation(hz, 1) + 0.4
    switch (kind) {
      case 'measured-left':
        return { hz, db: clamp(left, -17, 17) }
      case 'measured-right':
        return { hz, db: clamp(right, -17, 17) }
      case 'average':
        return { hz, db: clamp((left + right) / 2, -17, 17) }
      case 'before':
        return { hz, db: clamp((left + right) / 2, -17, 17) }
      case 'corrected':
      case 'after': {
        const average = (left + right) / 2
        const corrected = average - roomDeviation(hz, 0) * 0.78
        return { hz, db: clamp(corrected, -17, 17) }
      }
      case 'target':
      default:
        return { hz, db: target }
    }
  })
}

/** Deterministic per-spot curves around the measured average, wider in the bass. */
export function mockSpotCurves(
  pointIds: ReadonlyArray<string>,
  values: TargetValues = DEFAULT_TARGET_VALUES,
): SurveySpotCurve[] {
  const average = mockRoomCurve('average', values)
  return pointIds.map((pointId, spot) => ({
    pointId,
    magnitude: average.map(({ hz, db }) => {
      const log = Math.log2(hz)
      const spread = 1.1 + 2.4 * Math.exp(-((log - Math.log2(80)) ** 2) / 0.9)
      return {
        hz,
        db: clamp(db + 0.8 * spread * Math.sin(spot * 1.7 + log * (1 + spot * 0.13)), -17, 17),
      }
    }),
  }))
}

export function buildAnalysis(draft: SurveyDraft): AnalysisResult {
  const captured = draft.points.filter((point) => point.captured)
  const active = captured.filter((point) => point.active)
  const excluded = captured.length - active.length
  return {
    captured: captured.length,
    excluded,
    active: active.length,
    rt60S: 0.31,
    modes: [
      { hz: 58, gainDb: -8.3, q: 5.2 },
      { hz: 92, gainDb: -6.1, q: 4.6 },
      { hz: 141, gainDb: -3.8, q: 6.8 },
    ],
    measuredLeft: mockRoomCurve('measured-left', draft.targetValues),
    measuredRight: mockRoomCurve('measured-right', draft.targetValues),
    spots: mockSpotCurves(
      captured.map((point) => point.id),
      draft.targetValues,
    ),
    average: mockRoomCurve('average', draft.targetValues),
    target: mockRoomCurve('target', draft.targetValues),
    overfitRisk: active.length < 4,
  }
}

export function buildDesign(
  draft: SurveyDraft,
  analysis: AnalysisResult,
  targetValues: TargetValues = draft.targetValues,
): CorrectionDesign {
  const settings = draft.correction
  const amount = clamp(settings.amount, 0, 100)
  const bandCount = analysis.overfitRisk ? 10 : 14
  const safetyGainDb = -(
    4.5 +
    Math.max(0, settings.boostLfDb - 6) * 0.8 +
    Math.max(0, settings.boostHfDb - 3) * 0.5
  )
  return {
    bands: bandCount,
    latencyMs: settings.latency === 'minimum' ? 2.1 : settings.latency === 'mixed' ? 8.4 : 21.3,
    safetyGainDb: Number(safetyGainDb.toFixed(1)),
    maxBoostDb: Number((Math.min(settings.boostLfDb, 6.4) * 0.65).toFixed(1)),
    amount,
    latency: settings.latency,
    abstainedHz: analysis.overfitRisk ? [60, 90] : null,
    before: mockRoomCurve('before', targetValues),
    after: mockRoomCurve(amount >= 50 ? 'after' : 'before', targetValues),
    target: mockRoomCurve('target', targetValues),
  }
}

/**
 * Browser-preview scorecard. The RMS and spatial numbers are designed
 * examples; latency and RT60 come from the saved design/analysis when the
 * caller has them, so the preview does not invent a second set of values.
 */
export function buildVerification(
  outcome: VerificationOutcome,
  baseline: { latencyMs?: number | null; rt60S?: number | null } = {},
): VerificationResult {
  const latency = baseline.latencyMs ?? null
  const rt60 = baseline.rt60S ?? null
  const latencyLabel = latency === null ? '—' : `${latency.toFixed(1)} ms`
  const pass = outcome === 'pass'
  const marginal = outcome === 'marginal'
  const rmsAfter = pass ? 1.4 : marginal ? 1.9 : 3.4
  const spatialAfter = pass ? 1.1 : marginal ? 1.3 : 1.8
  const note = pass
    ? 'Deviation is inside the ±2 dB window from 45 Hz to 16 kHz.'
    : marginal
      ? '80–160 Hz improved less than predicted (1.9 dB vs 1.2 dB).'
      : 'Verification is worse than before above 2 kHz. Keep the previous filter.'
  return {
    outcome,
    comparedWith: 'uncorrected',
    rmsBeforeDb: 2.8,
    rmsAfterDb: rmsAfter,
    spatialBeforeDb: 1.6,
    spatialAfterDb: spatialAfter,
    rt60S: rt60,
    latencyMs: latency,
    clipping: 'none',
    note,
    rows: [
      {
        label: 'RMS deviation',
        before: '2.8 dB',
        after: `${rmsAfter.toFixed(1)} dB`,
        state: pass ? 'pass' : marginal ? 'marginal' : 'fail',
      },
      {
        label: 'Spatial variance',
        before: '1.6 dB',
        after: `${spatialAfter.toFixed(1)} dB`,
        state: pass ? 'pass' : marginal ? 'marginal' : 'fail',
      },
      {
        label: 'RT60',
        before: rt60 === null ? '—' : `${rt60.toFixed(2)} s`,
        after: 'not corrected',
        state: 'pass',
      },
      { label: 'Latency', before: latencyLabel, after: latencyLabel, state: 'pass' },
      { label: 'Clipping', before: 'none', after: 'none', state: 'pass' },
    ],
  }
}
