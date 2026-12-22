import { describe, expect, it } from 'vitest'
import { defaultBand } from '@/lib/eq'
import type { CorrectionSettings, GlobalEq } from '@/types'
import { appliedResponse, curveName, largestCorrection } from './HomePage'

const flatEq: GlobalEq = {
  enabled: true,
  preampDb: 0,
  graphic: { enabled: false, bandsDb: [] },
  parametric: { enabled: false, bands: [] },
}

const profile: CorrectionSettings = {
  enabled: true,
  source: 'room',
  preampDb: -6,
  bands: [{ ...defaultBand(), frequencyHz: 52, gainDb: -6, q: 4 }],
}

describe('Home correction curve', () => {
  it('draws the filters of the profile', () => {
    const on = largestCorrection(appliedResponse(flatEq, profile))
    expect(on?.db).toBeLessThan(-5)
    expect(on?.hz).toBeGreaterThan(45)
    expect(on?.hz).toBeLessThan(60)
    expect(largestCorrection(appliedResponse(flatEq, null))).toBeNull()
  })

  it('adds the target where it is a layer of its own', () => {
    const bass = { bassDb: 6, tiltDb: 0, trebleDb: 0, earGainDb: 0 }
    const [low] = appliedResponse(flatEq, null, bass)
    expect(low.db).toBeCloseTo(6, 0)
    expect(appliedResponse(flatEq, null)[0].db).toBe(0)
  })

  it('counts a filter of one side for that side only', () => {
    const cut = profile.bands[0]
    const bands = [
      { ...cut, channel: 'left' as const },
      { ...cut, channel: 'right' as const },
    ]
    // Both speakers play the same 6 dB cut, not a 12 dB one. The chart's points
    // can miss the exact centre of a narrow filter, so this allows 0.5 dB.
    const largest = largestCorrection(appliedResponse(flatEq, { ...profile, bands }))
    expect(largest?.db).toBeCloseTo(-6, 0)
  })

  it('names what bends it', () => {
    const boost = { ...defaultBand(), frequencyHz: 1000, gainDb: 9, q: 1 }
    const eq = { ...flatEq, parametric: { enabled: true, bands: [boost] } }
    const flat = { ...profile, bands: [] }
    const bass = { bassDb: 6, tiltDb: 0, trebleDb: 0, earGainDb: 0 }
    expect(curveName(flatEq, flat)).toBe('Correction')
    expect(curveName(flatEq, profile)).toBe('Correction')
    expect(curveName(eq, flat)).toBe('EQ')
    expect(curveName({ ...eq, enabled: false }, flat)).toBe('Correction')
    expect(curveName(eq, profile)).toBe('Correction + EQ')
    expect(curveName(eq, flat, bass)).toBe('Correction + EQ')
  })

  it('marks nothing under 1 dB', () => {
    expect(
      largestCorrection([
        { hz: 100, db: 0.9 },
        { hz: 200, db: -0.5 },
      ]),
    ).toBeNull()
    expect(
      largestCorrection([
        { hz: 100, db: 2 },
        { hz: 200, db: -3 },
      ]),
    ).toEqual({
      hz: 200,
      db: -3,
    })
  })
})
