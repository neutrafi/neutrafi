import { describe, expect, it } from 'vitest'
import { micRangeFor } from '@/lib/strength'
import { createDraft, normalizeDraft } from './draft'
import { surveyReducer } from './reducer'
import { createInitialState } from './selectors'
import type { ImportedMicInfo, SurveyDraft } from './types'

const UMIK: ImportedMicInfo = {
  fileName: 'umik.txt',
  model: 'UMIK-1',
  serial: null,
  orientation: 0,
  pointCount: 3,
  minHz: 20,
  maxHz: 20_000,
}

/** A phone survey whose earlier wired mic had a calibration file. */
function phoneDraft(micId: string): SurveyDraft {
  const base = createDraft()
  return {
    ...base,
    micId,
    importedMic: UMIK,
    setup: { ...base.setup, micSource: 'phone' },
  }
}

describe('a calibration file the survey no longer uses', () => {
  it('does not make an uncalibrated phone count as calibrated', () => {
    const state = surveyReducer(createInitialState(phoneDraft('imported')), {
      type: 'setMic',
      micId: 'native',
      orientation: 0,
    })
    expect(state.draft.importedMic).toBeNull()
    // Only the bass of a phone without a file is trusted.
    expect(micRangeFor(state.draft)).toBe('phoneBass')
  })

  it('is dropped from a draft that was saved with it', () => {
    expect(micRangeFor(normalizeDraft(phoneDraft('native')))).toBe('phoneBass')
    expect(normalizeDraft(phoneDraft('imported')).importedMic).toEqual(UMIK)
  })
})
