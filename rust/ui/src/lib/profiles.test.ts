import { describe, expect, it } from 'vitest'
import { makeHeadphoneProfile } from './profiles'

describe('makeHeadphoneProfile', () => {
  it('adds no target of its own to an imported correction', () => {
    const profile = makeHeadphoneProfile({
      modelName: 'My HD 600',
      source: 'ParametricEQ.txt',
      fileSha256: 'a'.repeat(64),
      kind: 'parametric',
      bands: [],
      points: [],
      preampDb: -6.2,
    })
    // The app plays the Target of the output; the plug-in would play this one.
    expect(profile.eq.target).toEqual({
      preset: 'flat',
      params: { bassDb: 0, tiltDbAt20k: 0, trebleDb: 0 },
      shape: { earGainDb: 0 },
    })
  })
})
