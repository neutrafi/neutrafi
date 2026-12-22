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
  const iphone = (id: string) => ({ id, label: 'iPhone' })
  const file = (id: string, phoneId: string) =>
    mic({ id, phoneId, model: 'iPhone', calibrationText: `${PHONE_FILE_HEADER}\n* ${id}\n` })
  const found = (mics: SavedMic[], phone: string, paired: string[]) => {
    const match = phoneCalibrationFor(library(mics), iphone(phone), paired.map(iphone))
    return match && [match.file.id, match.own]
  }

  it('is the newest file made with the phone, whatever else has its name', () => {
    const files = [file('old', 'a'), file('new', 'a'), file('other', 'b')]
    expect(found(files, 'a', ['a', 'b'])).toEqual(['new', true])
    expect(found(files, 'b', ['a', 'b'])).toEqual(['other', true])
  })

  it('is only offered to a phone that shares its name with a paired one', () => {
    expect(found([file('one', 'a')], 'b', ['a', 'b'])).toEqual(['one', false])
    // Two phones have this name; the one with the file was forgotten.
    expect(found([file('one', 'gone')], 'b', ['a', 'b'])).toEqual(['one', false])
  })

  it('follows a phone that was paired again', () => {
    expect(found([file('old', 'gone'), file('new', 'gone')], 'b', ['b'])).toEqual(['new', true])
    // Files of two forgotten phones: either could be this one.
    expect(found([file('one', 'gone'), file('two', 'gone too')], 'b', ['b'])).toEqual([
      'two',
      false,
    ])
  })

  it('ignores a file without the phone header and one with another name', () => {
    const plain = { ...file('plain', 'a'), calibrationText: '20 0\n100 1' }
    expect(found([plain, mic({})], 'a', ['a'])).toBeNull()
  })
})
