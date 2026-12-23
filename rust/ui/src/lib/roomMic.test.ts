import { beforeEach, describe, expect, it } from 'vitest'
import { addMic } from '@/lib/micLibrary'
import { micCalibrationFromSummary, micFor } from '@/lib/roomApi'
import { createDraft } from '@/lib/survey'

const IMPORTED = {
  fileName: 'umik-1_90deg.txt',
  model: 'UMIK-1',
  serial: '7012345',
  orientation: 90 as const,
  pointCount: 3,
  minHz: 20,
  maxHz: 20000,
}

describe('micCalibrationFromSummary', () => {
  it('does not take a miniDSP Sens Factor for the sensitivity', () => {
    const summary = {
      model: null,
      serial: '7012345',
      orientation: '90',
      sensFactorDb: -1.2,
      sensitivityDbfsAt94Db: null,
      minHz: 20,
      maxHz: 20000,
      pointCount: 0,
      points: [],
      correction: [],
      polarity: 'response' as const,
      sha256: '',
    }
    const read = (sensitivityDbfsAt94Db: number | null) =>
      micCalibrationFromSummary({ ...summary, sensitivityDbfsAt94Db }, 'umik.txt', '').sensitivityDb
    expect(read(null)).toBeNull()
    expect(read(-38)).toBe(-38)
  })
})

describe('micFor', () => {
  beforeEach(() => localStorage.clear())

  it('sends no model or serial for a draft without a calibration file', () => {
    const mic = micFor(createDraft({ micId: 'native' }))
    expect(mic).not.toHaveProperty('model')
    expect(mic).not.toHaveProperty('serial')
    expect(mic).toEqual({ orientation: '0' })
  })

  it('takes the file text from the library when a resumed survey has none in memory', () => {
    addMic({
      model: 'UMIK-1',
      serial: '7012345',
      orientation: 90,
      sensitivityDb: null,
      range: '20–20000 Hz',
      points: 3,
      fileName: 'umik-1_90deg.txt',
      calibrationText: '20 1.0\n1000 0.0\n20000 -2.0\n',
    })
    const mic = micFor(createDraft({ micId: 'imported', importedMic: IMPORTED }))
    expect(mic?.calibrationText).toBe('20 1.0\n1000 0.0\n20000 -2.0\n')
    expect(mic?.model).toBe('UMIK-1')
  })

  it('names the file when neither the draft nor the library holds it', () => {
    expect(() => micFor(createDraft({ micId: 'imported', importedMic: IMPORTED }))).toThrow(
      'umik-1_90deg.txt',
    )
  })
})
