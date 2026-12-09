/**
 * Custom room target editing: pure helpers for the Custom target editor.
 *
 * Rust (`nf_target::curve_file`) parses, validates and evaluates the stored
 * curve and re-normalises it to 0 dB at 1 kHz. This module only keeps edited
 * points inside the editor's range and draws them.
 */
import type { CustomCurve, ResponsePoint } from '@/types'

/** `nf_target::curve_file` storage limits. */
export const MAX_CUSTOM_POINTS = 512
const STORED_HZ = { min: 10, max: 24_000 } as const
const STORED_MAX_ABS_DB = 30

/** What the editor lets a point reach. */
export const EDIT_HZ = { min: 20, max: 20_000 } as const
export const EDIT_MAX_ABS_DB = 12
export const KEY_STEP_DB = 0.5
/** Neighbouring points stay at least this far apart, in octaves. */
const MIN_GAP_OCTAVES = 1 / 24

/** Where a new curve starts, from the design board. */
export const START_FREQUENCIES = [30, 60, 120, 300, 1000, 3000, 8000, 16000] as const

/** Display smoothing choices in octaves; 0 is off. */
export const SMOOTHING_OCTAVES = [0, 1 / 6, 1 / 3, 1 / 2, 1] as const
export const DEFAULT_SMOOTHING_INDEX = 2

export type CurvePoint = { hz: number; db: number }

function clamp(value: number, min: number, max: number): number {
  return Math.min(max, Math.max(min, value))
}

export function clampDb(db: number): number {
  if (!Number.isFinite(db)) return 0
  return Math.round(clamp(db, -EDIT_MAX_ABS_DB, EDIT_MAX_ABS_DB) * 10) / 10
}

function roundHz(hz: number): number {
  return hz >= 100 ? Math.round(hz) : Math.round(hz * 10) / 10
}

/** Gain at `hz`, linear on a log-frequency axis, held flat past the ends. */
export function interpolateDb(points: readonly CurvePoint[], hz: number): number {
  if (points.length === 0) return 0
  if (hz <= points[0].hz) return points[0].db
  const last = points[points.length - 1]
  if (hz >= last.hz) return last.db
  const upper = points.findIndex((point) => point.hz >= hz)
  const a = points[upper - 1]
  const b = points[upper]
  const t = Math.log2(hz / a.hz) / (Math.log2(b.hz / a.hz) || 1)
  return a.db + (b.db - a.db) * t
}

/** A new custom curve that follows a card's curve at the start frequencies. */
export function curveFromCard(card: readonly ResponsePoint[]): CurvePoint[] {
  return START_FREQUENCIES.map((hz) => ({ hz, db: clampDb(interpolateDb(card, hz)) }))
}

/**
 * Imported or stored points brought into the editor's range: points outside
 * 20 Hz–20 kHz are dropped, with the curve's value kept at each edge, and
 * gains are clamped to ±12 dB.
 */
export function fitToEditor(points: readonly CurvePoint[]): CurvePoint[] {
  const sorted = [...points].sort((a, b) => a.hz - b.hz)
  if (sorted.length === 0) return []
  const inside = sorted.filter((point) => point.hz >= EDIT_HZ.min && point.hz <= EDIT_HZ.max)
  const fitted = [...inside]
  if (sorted[0].hz < EDIT_HZ.min && inside[0]?.hz !== EDIT_HZ.min) {
    fitted.unshift({ hz: EDIT_HZ.min, db: interpolateDb(sorted, EDIT_HZ.min) })
  }
  if (sorted[sorted.length - 1].hz > EDIT_HZ.max && inside.at(-1)?.hz !== EDIT_HZ.max) {
    fitted.push({ hz: EDIT_HZ.max, db: interpolateDb(sorted, EDIT_HZ.max) })
  }
  return fitted.map((point) => ({ hz: point.hz, db: clampDb(point.db) }))
}

/**
 * `points` with point `index` moved. The frequency stays between its
 * neighbours and inside 20 Hz–20 kHz; the gain stays inside ±12 dB.
 */
export function movePoint(
  points: readonly CurvePoint[],
  index: number,
  to: { hz?: number; db?: number },
): CurvePoint[] {
  const point = points[index]
  if (!point) return [...points]
  const gap = 2 ** MIN_GAP_OCTAVES
  const low = Math.max(EDIT_HZ.min, index > 0 ? points[index - 1].hz * gap : EDIT_HZ.min)
  const high = Math.min(
    EDIT_HZ.max,
    index < points.length - 1 ? points[index + 1].hz / gap : EDIT_HZ.max,
  )
  const hz =
    to.hz === undefined || !Number.isFinite(to.hz) || low > high
      ? point.hz
      : clamp(roundHz(to.hz), low, high)
  const db = to.db === undefined ? point.db : clampDb(to.db)
  return points.map((entry, at) => (at === index ? { hz, db } : entry))
}

/**
 * `points` with a point added on the line at `hz`, and its index. Refused
 * (returns `null`) next to an existing point, outside the range, or when full.
 */
export function addPoint(
  points: readonly CurvePoint[],
  hz: number,
): { points: CurvePoint[]; index: number } | null {
  if (!Number.isFinite(hz) || points.length >= MAX_CUSTOM_POINTS) return null
  const at = roundHz(clamp(hz, EDIT_HZ.min, EDIT_HZ.max))
  const tooClose = points.some((point) => Math.abs(Math.log2(point.hz / at)) < MIN_GAP_OCTAVES)
  if (tooClose) return null
  const point = { hz: at, db: clampDb(interpolateDb(points, at)) }
  const index = points.filter((entry) => entry.hz < at).length
  return { points: [...points.slice(0, index), point, ...points.slice(index)], index }
}

/**
 * The curve on 96 log-spaced points from 20 Hz to 20 kHz, averaged over a
 * window `octaves` wide for display. 0 draws the straight segments.
 */
export function smoothCurve(points: readonly CurvePoint[], octaves: number): ResponsePoint[] {
  if (points.length === 0) return []
  const grid = Array.from({ length: 96 }, (_, index) => 20 * 1000 ** (index / 95))
  if (!(octaves > 0)) return grid.map((hz) => ({ hz, db: interpolateDb(points, hz) }))
  const half = octaves / 2
  const taps = 9
  return grid.map((hz) => {
    let sum = 0
    for (let tap = 0; tap < taps; tap += 1) {
      const offset = -half + (octaves * tap) / (taps - 1)
      sum += interpolateDb(points, hz * 2 ** offset)
    }
    return { hz, db: sum / taps }
  })
}

/** "1/3 octave", or "Off". */
export function smoothingLabel(octaves: number): string {
  if (!(octaves > 0)) return 'Off'
  if (octaves >= 1) return '1 octave'
  return `1/${Math.round(1 / octaves)} octave`
}

/** The points as a stored curve, or `null` when Rust would reject them. */
export function toCustomCurve(points: readonly CurvePoint[]): CustomCurve | null {
  const curve = { points: points.map((point) => ({ hz: point.hz, db: point.db })) }
  return isValidCustomCurve(curve) ? curve : null
}

/** Mirrors `CustomCurve::validate`, so stored input that Rust rejects is dropped. */
export function isValidCustomCurve(value: unknown): value is CustomCurve {
  const points = (value as CustomCurve | null | undefined)?.points
  if (!Array.isArray(points) || points.length < 2 || points.length > MAX_CUSTOM_POINTS) {
    return false
  }
  return points.every((point, index) => {
    const ok =
      typeof point?.hz === 'number' &&
      typeof point?.db === 'number' &&
      Number.isFinite(point.hz) &&
      Number.isFinite(point.db) &&
      point.hz >= STORED_HZ.min &&
      point.hz <= STORED_HZ.max &&
      Math.abs(point.db) <= STORED_MAX_ABS_DB
    return ok && (index === 0 || point.hz > points[index - 1].hz)
  })
}

/** "120 Hz, +1.5 dB", the accessible name of a point. */
export function pointLabel(point: CurvePoint): string {
  const hz =
    point.hz >= 1000 ? `${Number((point.hz / 1000).toFixed(1))} kHz` : `${Math.round(point.hz)} Hz`
  const sign = point.db > 0 ? '+' : point.db < 0 ? '−' : ''
  return `${hz}, ${sign}${Math.abs(point.db).toFixed(1)} dB`
}
