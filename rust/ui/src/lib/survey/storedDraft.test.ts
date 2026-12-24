import { afterEach, describe, expect, it } from 'vitest'
import { createSurveyEngine } from '@/lib/roomApi'
import { createDraft } from './draft'
import { STEP_INDEX } from './flow'
import { DRAFT_STORAGE_KEY, loadSavedDraft } from './storage'

afterEach(() => window.localStorage.clear())

describe('the stored draft of another survey', () => {
  it('survives the demo room, applied or left', async () => {
    const kept = { ...createDraft({ step: 'measure' }), id: 'survey-kept' }
    window.localStorage.setItem(DRAFT_STORAGE_KEY, JSON.stringify(kept))

    const applied = createSurveyEngine()
    await applied.startDemo()
    expect(loadSavedDraft()?.id).toBe('survey-kept')
    applied.goToStep(STEP_INDEX.apply)
    await applied.saveAndVerify()
    applied.acceptVerification()
    expect(applied.getState().accepted).toBe(true)
    expect(loadSavedDraft()?.id).toBe('survey-kept')

    const left = createSurveyEngine()
    await left.startDemo()
    left.exitSurvey(false)
    expect(loadSavedDraft()?.id).toBe('survey-kept')
  })
})
