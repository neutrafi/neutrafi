import { describe, expect, it } from 'vitest'
import {
  EDIT_MAX_ABS_DB,
  MAX_CUSTOM_POINTS,
  START_FREQUENCIES,
  addPoint,
  curveFromCard,
  fitToEditor,
  interpolateDb,
  isValidCustomCurve,
  movePoint,
  pointLabel,
  smoothCurve,
  smoothingLabel,
  toCustomCurve,
} from './customCurve'

const line = [
  { hz: 20, db: 6 },
  { hz: 1000, db: 0 },
  { hz: 20000, db: -4 },
]

describe('customCurve', () => {
  it('interpolates on a log axis and holds the ends', () => {
    expect(interpolateDb(line, 10)).toBe(6)
    expect(interpolateDb(line, 30000)).toBe(-4)
    expect(interpolateDb(line, Math.sqrt(1000 * 20000))).toBeCloseTo(-2, 9)
    expect(interpolateDb([], 100)).toBe(0)
  })

  it('starts from a card at the board frequencies, clamped to ±12 dB', () => {
    const points = curveFromCard([
      { hz: 20, db: 20 },
      { hz: 20000, db: -20 },
    ])
    expect(points.map((point) => point.hz)).toEqual([...START_FREQUENCIES])
    expect(points.every((point) => Math.abs(point.db) <= EDIT_MAX_ABS_DB)).toBe(true)
    expect(points[0].db).toBe(12)
  })

  it('moves a point inside its neighbours and the range', () => {
    const points = curveFromCard(line)
    const up = movePoint(points, 2, { db: points[2].db + 0.5 })
    expect(up[2]).toEqual({ hz: 120, db: points[2].db + 0.5 })
    expect(up[1]).toBe(points[1])
    expect(movePoint(points, 2, { db: 40 })[2].db).toBe(12)
    expect(movePoint(points, 2, { db: -40 })[2].db).toBe(-12)
    expect(movePoint(points, 2, { hz: 5 })[2].hz).toBeGreaterThan(60)
    expect(movePoint(points, 2, { hz: 5000 })[2].hz).toBeLessThan(300)
    expect(movePoint(points, 0, { hz: 1 })[0].hz).toBe(20)
    expect(movePoint(points, 7, { hz: 50000 })[7].hz).toBe(20000)
    expect(movePoint(points, 2, { db: Number.NaN })[2].db).toBe(0)
  })

  it('adds a point on the line in order, but not on top of another', () => {
    const points = curveFromCard(line)
    const added = addPoint(points, 2000)
    expect(added?.index).toBe(5)
    expect(added?.points).toHaveLength(points.length + 1)
    expect(added?.points[5].db).toBeCloseTo(interpolateDb(points, 2000), 1)
    expect(addPoint(points, 1001)).toBeNull()
    expect(addPoint(points, Number.NaN)).toBeNull()
    const full = Array.from({ length: MAX_CUSTOM_POINTS }, (_, i) => ({ hz: 20 + i, db: 0 }))
    expect(addPoint(full, 15000)).toBeNull()
  })

  it('fits imported points into 20 Hz–20 kHz and ±12 dB', () => {
    const fitted = fitToEditor([
      { hz: 10, db: 20 },
      { hz: 1000, db: 0 },
      { hz: 24000, db: -14 },
    ])
    expect(fitted[0].hz).toBe(20)
    expect(fitted[0].db).toBe(12)
    expect(fitted.at(-1)?.hz).toBe(20000)
    expect(fitted.at(-1)?.db).toBe(-12)
    expect(fitToEditor([])).toEqual([])
  })

  it('smooths for display without moving a straight line', () => {
    const flat = smoothCurve(
      [
        { hz: 20, db: 3 },
        { hz: 20000, db: 3 },
      ],
      1 / 3,
    )
    expect(flat).toHaveLength(96)
    expect(flat.every((point) => Math.abs(point.db - 3) < 1e-9)).toBe(true)
    const step = [
      { hz: 20, db: 0 },
      { hz: 999, db: 0 },
      { hz: 1001, db: 10 },
      { hz: 20000, db: 10 },
    ]
    const at1k = (octaves: number) =>
      smoothCurve(step, octaves).reduce((best, point) =>
        Math.abs(point.hz - 1000) < Math.abs(best.hz - 1000) ? point : best,
      )
    expect(at1k(1 / 3).db).toBeGreaterThan(0.5)
    expect(at1k(1 / 3).db).toBeLessThan(9.5)
    expect(smoothingLabel(1 / 3)).toBe('1/3 octave')
    expect(smoothingLabel(0)).toBe('Off')
    expect(smoothingLabel(1)).toBe('1 octave')
  })

  it('validates like the Rust curve and labels points', () => {
    expect(toCustomCurve(line)).toEqual({ points: line })
    expect(toCustomCurve([line[0]])).toBeNull()
    expect(isValidCustomCurve({ points: [line[1], line[0]] })).toBe(false)
    expect(isValidCustomCurve({ points: [line[0], { hz: 1000, db: 31 }] })).toBe(false)
    expect(isValidCustomCurve(null)).toBe(false)
    expect(pointLabel({ hz: 120, db: 1.5 })).toBe('120 Hz, +1.5 dB')
    expect(pointLabel({ hz: 3000, db: -2 })).toBe('3 kHz, −2.0 dB')
  })
})
