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
    expect(activated.tone.target.preset).toBe('flat')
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

  it('rejects a gain outside the correction caps', async () => {
    await expect(
      api.headphoneImportText('Filter 1: ON PK Fc 1000 Hz Gain 9 dB Q 1.0', 'Too loud'),
    ).rejects.toMatchObject({
      code: 'headphone.import.line',
      line: 1,
    })
  })
})
