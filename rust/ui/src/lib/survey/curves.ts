import type { ResponsePoint } from '@/types'
import type { SurveyRoomDeviation } from './types'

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
