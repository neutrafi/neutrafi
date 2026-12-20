import { beforeEach, describe, expect, it } from 'vitest'
import * as api from './api'
import { resetMockBackend } from './mock'
import { presetById, targetParams, targetShape } from './target'

beforeEach(() => {
  resetMockBackend()
})

describe('profile mock API', () => {
  it('seeds Studio room and Flat and switches the active pointer', async () => {
    const list = await api.profileList()
    expect(list.profiles.map((profile) => profile.id)).toEqual(['flat', 'studio-room'])
    expect(list.activeId).toBe('studio-room')

    const activated = await api.profileActivate('flat')
    expect(activated.id).toBe('flat')
    expect(activated.eq.target.preset).toBe('flat')
    expect((await api.profileList()).activeId).toBe('flat')
  })

  it('saves a profile and lists it by display name', async () => {
    const profile = await api.profileGet('studio-room')
    const saved = await api.profileSave({ ...profile, name: 'My treated room' })
    expect(saved.name).toBe('My treated room')

    const list = await api.profileList()
    expect(list.profiles.find((row) => row.id === saved.id)?.name).toBe('My treated room')
  })

  it('reports a structured not-found error', async () => {
    await expect(api.profileGet('missing')).rejects.toMatchObject({
      code: 'profile.not_found',
      message: 'profile `missing` not found',
    })
  })
})

describe('target_sample mock', () => {
  it('returns one dB value per point and stays 0 dB at 1 kHz', async () => {
    const values = presetById('preference').values
    const response = await api.targetSample(
      targetParams(values),
      [20, 1000, 20000],
      targetShape(values),
    )
    expect(response).toHaveLength(3)
    expect(response[1]).toBeCloseTo(0, 5)
    expect(response[0]).toBeGreaterThan(3)
    expect(response[2]).toBeLessThan(-3)
  })
})

describe('headphone import mock', () => {
  const synthetic = `Preamp: -6.0 dB
Filter 1: ON LSC Fc 105 Hz Gain 5.5 dB Q 0.700
Filter 2: ON PK Fc 3000 Hz Gain 3.0 dB Q 1.200`

  it('parses a synthetic ParametricEQ file', async () => {
    const correction = await api.headphoneImportText(synthetic, 'My HD 600')
    expect(correction.kind).toBe('parametric')
    expect(correction.modelName).toBe('My HD 600')
    expect(correction.bands).toHaveLength(2)
    expect(correction.preampDb).toBe(-6)
    expect(correction.fileSha256).toMatch(/^[0-9a-f]{64}$/)
  })

  it('surfaces a line-numbered parse error', async () => {
    await expect(
      api.headphoneImportText('Filter 1: ON PK Fc nope Hz Gain 3 dB Q 1.0', 'Bad file'),
    ).rejects.toMatchObject({
      code: 'headphone.import.line',
      line: 1,
      message: 'missing or invalid Fc frequency',
    })
  })

  it('accepts a headphone gain up to ±20 dB and rejects one past it', async () => {
    await expect(
      api.headphoneImportText('Filter 1: ON PK Fc 1000 Hz Gain 20 dB Q 1.0', 'At the cap'),
    ).resolves.toMatchObject({ modelName: 'At the cap' })
    await expect(
      api.headphoneImportText('Filter 1: ON PK Fc 1000 Hz Gain 21 dB Q 1.0', 'Too loud'),
    ).rejects.toMatchObject({
      code: 'headphone.import.line',
      line: 1,
      message: expect.stringContaining('headphone correction range -20..+20 dB'),
    })
  })
})

describe('correction compare-offset mock', () => {
  it('stores the offset and clears it with null', async () => {
    const set = await api.correctionSetCompareOffset(-3)
    expect(set.compareOffsetDb).toBe(-3)

    const read = await api.getCorrection()
    expect(read.compareOffsetDb).toBe(-3)

    const cleared = await api.correctionSetCompareOffset(null)
    expect(cleared.compareOffsetDb).toBe(0)
  })

  it('reports the mean level difference rounded to 0.1 dB', async () => {
    const frequencies = [20, 100, 1000, 10000]
    const before = [0, 0, 0, 0]
    const after = [-3, -3, -3, -3]
    await expect(api.correctionCompareOffsetDb(frequencies, before, after)).resolves.toBe(-3)

    await expect(
      api.correctionCompareOffsetDb(frequencies, before, [0, -1, -2, -3.4]),
    ).resolves.toBe(-1.6)
  })

  it('rejects mismatched response lengths', async () => {
    await expect(api.correctionCompareOffsetDb([20, 100], [0], [0, 0])).rejects.toMatchObject({
      code: 'correction.compare_offset',
    })
  })
})
