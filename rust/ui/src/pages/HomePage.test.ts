import { describe, expect, it } from 'vitest'
import { defaultBand } from '@/lib/eq'
import type { CorrectionSettings, GlobalEq } from '@/types'
import { appliedResponse, largestCorrection } from './HomePage'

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
