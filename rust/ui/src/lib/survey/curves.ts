import type { ResponsePoint } from '@/types'
import { DEFAULT_TARGET_VALUES, targetResponseDb } from '@/lib/target'
import type { TargetValues } from '@/lib/target'
import { clamp } from './draft'
import type {
  AnalysisResult,
  CorrectionDesign,
  SurveyDraft,
  SurveyRoomDeviation,
  SurveySpotCurve,
  VerificationOutcome,
  VerificationResult,
} from './types'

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

/** Mean ± one standard deviation across spot curves sharing one frequency grid. */
export function spotSpread(
  spots: ReadonlyArray<ReadonlyArray<ResponsePoint>>,
): { low: ResponsePoint[]; high: ResponsePoint[] } | null {
  if (spots.length < 2) return null
  const grid = spots[0]
  const stats = grid.map((point, index) => {
    const values = spots.map((curve) => curve[index]?.db ?? point.db)
    const mean = values.reduce((sum, value) => sum + value, 0) / values.length
    const sd = Math.sqrt(
      values.reduce((sum, value) => sum + (value - mean) ** 2, 0) / values.length,
    )
    return { hz: point.hz, mean, sd }
  })
  return {
    low: stats.map(({ hz, mean, sd }) => ({ hz, db: mean - sd })),
    high: stats.map(({ hz, mean, sd }) => ({ hz, db: mean + sd })),
  }
}

export function buildAnalysis(draft: SurveyDraft): AnalysisResult {
  const captured = draft.points.filter((point) => point.captured)
  const active = captured.filter((point) => point.active)
  const excluded = captured.length - active.length
  const coverage = clamp(0.26 + active.length * 0.085, 0.24, 0.94)
  const uncertaintyHighDb = clamp(2.6 - active.length * 0.19, 0.7, 2.8)
  return {
    captured: captured.length,
    excluded,
    active: active.length,
    coverage,
    uncertaintyHighDb,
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

function interpolateCurve(points: ResponsePoint[], hz: number): number | null {
  if (points.length < 2 || !Number.isFinite(hz) || hz <= 0) return null
  const first = points[0]
  const last = points[points.length - 1]
  if (hz < first.hz || hz > last.hz) return null
  for (let index = 0; index < points.length; index += 1) {
    const point = points[index]
    if (Math.abs(point.hz - hz) < 1e-9) return point.db
    if (index > 0 && hz > points[index - 1].hz && hz < point.hz) {
      const left = points[index - 1]
      const span = Math.log(point.hz / left.hz)
      if (Math.abs(span) < 1e-9) return point.db
      const t = Math.log(hz / left.hz) / span
      return left.db + (point.db - left.db) * t
    }
  }
  return null
}

/** RMS deviation between a measured curve and the target, per band. */
/** Words for a curve's peak and dip, read by screen readers beside its chart. */
export function curveSummary(points: ResponsePoint[]): string {
  const finite = points.filter((point) => Number.isFinite(point.db))
  if (finite.length === 0) return ''
  const hz = (value: number) =>
    value >= 1000 ? `${+(value / 1000).toFixed(1)} kHz` : `${Math.round(value)} Hz`
  const peak = finite.reduce((a, b) => (b.db > a.db ? b : a))
  const dip = finite.reduce((a, b) => (b.db < a.db ? b : a))
  return `Highest ${peak.db.toFixed(1)} dB at ${hz(peak.hz)}, lowest ${dip.db.toFixed(1)} dB at ${hz(dip.hz)}.`
}

export function curveDeviation(
  measured: ResponsePoint[],
  target: ResponsePoint[],
): SurveyRoomDeviation {
  const difference: number[] = []
  const frequencies: number[] = []
  for (const point of measured) {
    const reference = interpolateCurve(target, point.hz)
    if (reference === null) continue
    frequencies.push(point.hz)
    difference.push(point.db - reference)
  }
  const rms = (low: number, high: number) => {
    let sum = 0
    let count = 0
    frequencies.forEach((hz, index) => {
      if (hz >= low && hz <= high) {
        sum += difference[index] ** 2
        count += 1
      }
    })
    return count > 0 ? Math.sqrt(sum / count) : 0
  }
  return {
    rms20To200Db: rms(20, 200),
    rms200To10kDb: rms(200, 10_000),
    rms100To300Db: rms(100, 300),
    maxAbsDb: difference.reduce((peak, value) => Math.max(peak, Math.abs(value)), 0),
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
    rmsBeforeDb: 2.8,
    rmsAfterDb: rmsAfter,
    spatialBeforeDb: 1.6,
    spatialAfterDb: spatialAfter,
    rt60S: rt60 ?? 0,
    latencyMs: latency ?? 0,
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
