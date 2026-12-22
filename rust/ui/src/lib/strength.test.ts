import { describe, expect, it } from 'vitest'
import {
  DEFAULT_STRENGTH,
  MIC_RANGE_HZ,
  STRENGTH_PRESETS,
  automaticRange,
  correctionRange,
  micRangeFor,
  strengthCaps,
  validateCorrectionRange,
} from './strength'

describe('strength presets', () => {
  it('defaults to normal', () => {
    expect(DEFAULT_STRENGTH).toBe('normal')
  })
  it('matches the approved values', () => {
    expect(strengthCaps('gentle', 'calibrated')).toMatchObject({
      maxBoostDb: 1.5,
      maxCutDb: 6,
      maxBands: 8,
      amount: 0.7,
    })
    expect(strengthCaps('normal', 'calibrated')).toMatchObject({
      maxBoostDb: 3,
      maxCutDb: 12,
      maxBands: 16,
      amount: 1,
    })
    expect(strengthCaps('strong', 'calibrated')).toMatchObject({
      maxBoostDb: 6,
      maxCutDb: 12,
      maxBands: 16,
      amount: 1,
    })
  })
  it('limits an uncompensated phone to the bass region', () => {
    expect(strengthCaps('normal', 'phoneBass')).toMatchObject({ minHz: 20, maxHz: 350 })
    expect(strengthCaps('strong', 'calibrated')).toMatchObject({ minHz: 20, maxHz: 10_000 })
    expect(MIC_RANGE_HZ.phoneBass.maxHz).toBe(350)
  })
  it('labels every preset', () => {
    for (const preset of Object.values(STRENGTH_PRESETS)) {
      expect(preset.label.length).toBeGreaterThan(0)
      expect(preset.description.length).toBeGreaterThan(0)
    }
  })
})

describe('micRangeFor', () => {
  const draft = (micSource: 'device' | 'phone', importedMic: unknown, fullRange?: boolean) =>
    ({
      setup: { micSource, inputUid: 'umik' },
      micId: importedMic ? 'imported' : 'native',
      importedMic,
      points: [],
      correction: { fullRange },
    }) as unknown as Parameters<typeof micRangeFor>[0]

  it('keeps a phone without a file to the bass region unless full range is on', () => {
    expect(micRangeFor(draft('phone', null))).toBe('phoneBass')
    expect(micRangeFor(draft('phone', null, true))).toBe('calibrated')
    expect(micRangeFor(draft('phone', { model: 'x' }))).toBe('calibrated')
    expect(micRangeFor(draft('device', null))).toBe('calibrated')
  })
})

describe('correction range', () => {
  const draft = (rangeHz?: { minHz: number; maxHz: number } | null) =>
    ({
      setup: { micSource: 'device', inputUid: 'umik' },
      importedMic: null,
      points: [],
      correction: { rangeHz },
    }) as unknown as Parameters<typeof correctionRange>[0]

  it('validates the order, 20 Hz to 20 kHz and the microphone range', () => {
    const calibrated = { minHz: 20, maxHz: 10_000 }
    expect(validateCorrectionRange({ minHz: 40, maxHz: 8_000 }, calibrated)).toBeNull()
    expect(validateCorrectionRange({ minHz: 500, maxHz: 500 }, calibrated)).toMatch(/below/)
    expect(validateCorrectionRange({ minHz: 10, maxHz: 8_000 }, calibrated)).toMatch(/20 Hz/)
    expect(validateCorrectionRange({ minHz: 40, maxHz: 24_000 }, calibrated)).toMatch(/20 kHz/)
    expect(validateCorrectionRange({ minHz: 40, maxHz: 12_000 }, calibrated)).toMatch(/microphone/)
    expect(validateCorrectionRange({ minHz: 20, maxHz: 1_000 }, { minHz: 20, maxHz: 350 })).toMatch(
      /microphone/,
    )
  })

  it('uses a valid custom range and falls back to the microphone range', () => {
    expect(automaticRange(draft())).toEqual({ minHz: 20, maxHz: 10_000 })
    expect(correctionRange(draft())).toEqual({ minHz: 20, maxHz: 10_000 })
    expect(correctionRange(draft({ minHz: 40, maxHz: 4_000 }))).toEqual({
      minHz: 40,
      maxHz: 4_000,
    })
    expect(correctionRange(draft({ minHz: 40, maxHz: 12_000 }))).toEqual({
      minHz: 20,
      maxHz: 10_000,
    })
  })
})
