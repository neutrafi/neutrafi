import { describe, expect, it } from 'vitest'
import { isPhoneCalibration, PHONE_FILE_HEADER, type MicLibrary, type SavedMic } from './micLibrary'
import { phoneCalibrationFor } from './phoneCalibration'

function mic(overrides: Partial<SavedMic>): SavedMic {
  return {
    id: 'mic-1',
    model: 'Test Phone',
    serial: null,
    orientation: null,
    sensitivityDb: null,
    range: '20–20000 Hz',
    points: 2,
    fileName: 'phone.txt',
    calibrationText: `${PHONE_FILE_HEADER}\n100.00 1.00\n1000.00 0.00\n`,
    addedAt: '2026-01-01T00:00:00.000Z',
    ...overrides,
  }
}

function library(mics: SavedMic[]): MicLibrary {
  return { mics, defaultId: mics[0]?.id ?? null }
}

describe('isPhoneCalibration', () => {
  it('accepts text that starts with the phone header', () => {
    expect(isPhoneCalibration(`${PHONE_FILE_HEADER}\n100 1\n`)).toBe(true)
  })

  it('rejects an ordinary calibration file', () => {
    expect(isPhoneCalibration('20 0\n100 1')).toBe(false)
  })
})

describe('phoneCalibrationFor', () => {
  it('returns the last matching mic by model', () => {
    const first = mic({ id: 'first', calibrationText: `${PHONE_FILE_HEADER}\n100 1\n` })
    const last = mic({ id: 'last', calibrationText: `${PHONE_FILE_HEADER}\n200 2\n` })
    expect(phoneCalibrationFor(library([first, last]), 'Test Phone')?.id).toBe('last')
  })

  it('ignores a mic with the same model whose text lacks the header', () => {
    const plain = mic({ id: 'plain', calibrationText: '20 0\n100 1' })
    expect(phoneCalibrationFor(library([plain]), 'Test Phone')).toBeNull()
  })

  it('returns null for an unknown name', () => {
    expect(phoneCalibrationFor(library([mic({})]), 'Other Phone')).toBeNull()
  })
})
