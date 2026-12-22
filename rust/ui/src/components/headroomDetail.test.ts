import { expect, it } from 'vitest'
import type { CorrectionSnapshot } from '@/types'
import { headroomDetail } from './headroomDetail'

it('names the largest boost, or says that there is none', () => {
  const at = (peakGainDb: number, peakFrequencyHz: number) =>
    headroomDetail({
      stageCount: 2,
      bypassed: false,
      settings: { enabled: true },
      peakGainDb,
      peakFrequencyHz,
    } as CorrectionSnapshot)
  expect(at(2.04, 180.4)).toBe('Largest boost +2.0 dB at 180 Hz')
  // A room correction often only cuts.
  expect(at(0, 0)).toBe('No boost')
  expect(at(-3, 1000)).toBe('No boost')
})
