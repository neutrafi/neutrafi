import { describe, expect, it } from 'vitest'
import { micRangeFor } from '@/lib/strength'
import { createDraft, normalizeDraft } from './draft'
import { surveyReducer } from './reducer'
import { createInitialState } from './selectors'
import { withSetup } from './surveyMic'
import type { ImportedMicInfo, SurveyDraft, SurveySetup } from './types'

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

describe('the range of spots that several mics measured', () => {
  /** One spot of phone "a", then `inputUid` or phone "b" with a file takes over. */
  function takenOver(phoneFile: ImportedMicInfo | null, next: Partial<SurveySetup>): SurveyDraft {
    const draft = createDraft()
    const [first, ...others] = draft.points
    const phone = { ...draft.setup, micSource: 'phone' as const, phoneId: 'a' }
    const measured = {
      ...draft,
      ...{ setup: phone, micId: phoneFile ? 'imported' : 'native', importedMic: phoneFile },
      points: [{ ...first, captured: true, active: true, mic: 'phone:a' }, ...others],
    }
    const taken = withSetup(measured, { ...phone, ...next })
    return { ...taken, micId: 'imported', importedMic: UMIK }
  }
  const nextMics = [
    ['a wired mic', { micSource: 'device', inputUid: 'umik' }],
    ['another phone', { phoneId: 'b' }],
  ] as const

  it.each(nextMics)(
    'stays in the bass when %s takes over from a phone without a file',
    (_, next) => {
      const draft = takenOver(null, next)
      expect(micRangeFor(draft)).toBe('phoneBass')
      const chosen = { ...draft, correction: { ...draft.correction, fullRange: true } }
      expect(micRangeFor(chosen)).toBe('calibrated')
      const leftOut = draft.points.map((point) => ({ ...point, active: false }))
      expect(micRangeFor({ ...draft, points: leftOut })).toBe('calibrated')
    },
  )

  it.each(nextMics)('is full when %s takes over from a phone with a file', (_, next) => {
    expect(micRangeFor(takenOver(UMIK, next))).toBe('calibrated')
  })
})
