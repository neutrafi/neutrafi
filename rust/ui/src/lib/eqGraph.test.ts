import { describe, expect, it } from 'vitest'
import {
  bandAtPoint,
  canAddBand,
  clampBand,
  clampField,
  EQ_LIMITS,
  freqToX,
  gainToY,
  plotRect,
  selectionReducer,
  stepFrequency,
  stepGain,
  stepQ,
  xToFreq,
  yToGain,
} from './eqGraph'

const size = { width: 840, height: 250 }

describe('graph coordinate mapping', () => {
  it('maps 20 Hz and 20 kHz to the plot edges', () => {
    const plot = plotRect(size)
    expect(freqToX(20, size)).toBeCloseTo(plot.left, 6)
    expect(freqToX(20000, size)).toBeCloseTo(plot.left + plot.width, 6)
  })

  it('is logarithmic: each decade is a third of the width', () => {
    const plot = plotRect(size)
    expect(freqToX(200, size)).toBeCloseTo(plot.left + plot.width / 3, 6)
    expect(freqToX(2000, size)).toBeCloseTo(plot.left + (plot.width * 2) / 3, 6)
  })

  it('round-trips frequency and gain', () => {
    for (const hz of [20, 55, 440, 1000, 7777, 20000]) {
      expect(xToFreq(freqToX(hz, size), size)).toBeCloseTo(hz, 3)
    }
    for (const db of [-18, -7.5, 0, 3.2, 18]) {
      expect(yToGain(gainToY(db, size), size)).toBeCloseTo(db, 6)
    }
  })

  it('puts 0 dB in the vertical middle, boost above cut', () => {
    const plot = plotRect(size)
    expect(gainToY(0, size)).toBeCloseTo(plot.top + plot.height / 2, 6)
    expect(gainToY(6, size)).toBeLessThan(gainToY(-6, size))
  })

  it('clamps pointer positions outside the plot to the axis range', () => {
    expect(xToFreq(-100, size)).toBeCloseTo(20, 6)
    expect(xToFreq(5000, size)).toBeCloseTo(20000, 3)
    expect(yToGain(-50, size)).toBe(18)
    expect(yToGain(9999, size)).toBe(-18)
  })
})

describe('clamping to nf-eq limits', () => {
  it('clamps each field and reports it', () => {
    expect(clampField('gainDb', 40)).toEqual({ value: 24, clamped: true, valid: true })
    expect(clampField('gainDb', -40).value).toBe(-24)
    expect(clampField('frequencyHz', 0.2).value).toBe(1)
    expect(clampField('frequencyHz', 30000).value).toBe(24000)
    expect(clampField('q', 0).value).toBe(0.1)
    expect(clampField('q', 99).value).toBe(18)
    expect(clampField('q', 2)).toEqual({ value: 2, clamped: false, valid: true })
  })

  it('rejects non-finite values', () => {
    expect(clampField('q', NaN).valid).toBe(false)
    expect(clampField('gainDb', Infinity).valid).toBe(false)
  })

  it('clamps a whole band', () => {
    const band = clampBand({
      enabled: true,
      kind: 'peaking',
      frequencyHz: 99999,
      gainDb: -90,
      q: 0,
      channel: 'both',
    })
    expect([band.frequencyHz, band.gainDb, band.q]).toEqual([24000, -24, 0.1])
  })

  it('keyboard steps never leave the limits', () => {
    expect(stepGain(24, 1, false)).toBe(24)
    expect(stepGain(-24, -1, true)).toBe(-24)
    expect(stepGain(0, 1, false)).toBe(1)
    expect(stepGain(0, 1, true)).toBe(0.1)
    expect(stepQ(18, 1, false)).toBe(18)
    expect(stepQ(0.1, -1, false)).toBe(0.1)
    expect(stepFrequency(24000, 1, false)).toBe(24000)
    expect(stepFrequency(1000, 1, false)).toBeGreaterThan(1000)
    expect(stepFrequency(1000, 1, true)).toBeLessThan(stepFrequency(1000, 1, false))
  })

  it('builds a valid peaking band for a double-click point', () => {
    const band = bandAtPoint(freqToX(1000, size), gainToY(4, size), size)
    expect(band.kind).toBe('peaking')
    expect(band.frequencyHz).toBeCloseTo(1000, -1)
    expect(band.gainDb).toBeCloseTo(4, 1)
    expect(band.q).toBe(1)
  })

  it('enforces the band limit', () => {
    expect(canAddBand(EQ_LIMITS.maxBands - 1)).toBe(true)
    expect(canAddBand(EQ_LIMITS.maxBands)).toBe(false)
  })
})

describe('selection reducer', () => {
  it('selects and selects the added band', () => {
    expect(selectionReducer({ selected: null }, { type: 'select', index: 2 })).toEqual({
      selected: 2,
    })
    expect(selectionReducer({ selected: 0 }, { type: 'added', index: 3 })).toEqual({ selected: 3 })
  })

  it('moves selection to a neighbour when the selected band is removed', () => {
    expect(selectionReducer({ selected: 1 }, { type: 'removed', index: 1, remaining: 3 })).toEqual({
      selected: 1,
    })
    expect(selectionReducer({ selected: 2 }, { type: 'removed', index: 2, remaining: 2 })).toEqual({
      selected: 1,
    })
  })

  it('shifts the selection when an earlier band is removed', () => {
    expect(selectionReducer({ selected: 3 }, { type: 'removed', index: 0, remaining: 3 })).toEqual({
      selected: 2,
    })
    expect(selectionReducer({ selected: 0 }, { type: 'removed', index: 2, remaining: 3 })).toEqual({
      selected: 0,
    })
  })

  it('clears the selection when the last band is removed', () => {
    expect(selectionReducer({ selected: 0 }, { type: 'removed', index: 0, remaining: 0 })).toEqual({
      selected: null,
    })
  })
})
