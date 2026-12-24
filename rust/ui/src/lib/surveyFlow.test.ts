import { afterEach, describe, expect, it } from 'vitest'
import {
  DRAFT_STORAGE_KEY,
  STEP_INDEX,
  SURVEY_STEPS,
  continueHint,
  createDraft,
  createInitialState,
  hasUnresumableDraft,
  loadSavedDraft,
  readDraft,
  phaseIndexFor,
  stepPath,
  surveyPhases,
  surveyReducer,
  type SurveyAction,
  type SurveyState,
} from '@/lib/survey'
import { ROOM_MEASUREMENT_UNAVAILABLE } from '@/lib/measureApi'

const apply = (state: SurveyState, ...actions: SurveyAction[]) =>
  actions.reduce(surveyReducer, state)
const start = () => surveyReducer(createInitialState(createDraft()), { type: 'start' })
const resume = (draft: unknown) =>
  surveyReducer(createInitialState(createDraft()), {
    type: 'resume',
    draft: readDraft(JSON.parse(JSON.stringify(draft))),
  })

describe('one adaptive survey flow', () => {
  it('walks setup to apply in the v2 order', () => {
    expect(SURVEY_STEPS.map((step) => step.id)).toEqual([
      'setup',
      'speakers',
      'levels',
      'area',
      'measure',
      'results',
      'target',
      'strength',
      'listen',
      'apply',
    ])
    const state = start()
    expect(stepPath(state.draft)).toHaveLength(SURVEY_STEPS.length)
    expect(state.draft.area).toBe('seat')
    expect(state.draft.points).toHaveLength(15)
  })

  it('keeps mock devices when a browser preview draft is read', () => {
    const read = readDraft(createDraft())
    expect(read?.setup.inputUid).toBe('mock-umik-1')
    expect(read?.setup.outputUid).toBe('mock-system-output')
  })

  it('blocks setup with the system reason when measurement is unavailable', () => {
    const state = start()
    expect(continueHint(state, false)).toBe(ROOM_MEASUREMENT_UNAVAILABLE)
  })

  it('holds Setup for a microphone that is too slow for the sweep', () => {
    const at = (sampleRate: number) =>
      continueHint(apply(start(), { type: 'setSetup', patch: { sampleRate } }))
    expect(at(16_000)).toContain('This microphone runs at 16 kHz.')
    expect(at(32_000)).toContain('Choose another microphone.')
    expect(at(44_100) ?? '').not.toContain('kHz')
    // A phone records at its own rate.
    const patch = { sampleRate: 16_000, micSource: 'phone' as const }
    const phone = continueHint(apply(start(), { type: 'setSetup', patch }))
    expect(phone ?? '').not.toContain('kHz')
  })

  it('keeps Levels for a phone microphone', () => {
    let state = start()
    state = apply(state, { type: 'setSetup', patch: { micSource: 'phone' } })
    expect(stepPath(state.draft)).toContain(STEP_INDEX.levels)
    state = apply(state, { type: 'next' }, { type: 'next' })
    expect(state.stepIndex).toBe(STEP_INDEX.levels)
    state = surveyReducer(state, { type: 'back' })
    expect(state.stepIndex).toBe(STEP_INDEX.speakers)
  })

  it('groups the steps into Setup, Measure, Review and Listen & apply', () => {
    expect(surveyPhases().map((phase) => phase.label)).toEqual([
      'Setup',
      'Measure',
      'Review',
      'Listen & apply',
    ])
    expect(phaseIndexFor(STEP_INDEX.levels)).toBe(0)
    expect(phaseIndexFor(STEP_INDEX.area)).toBe(1)
    expect(phaseIndexFor(STEP_INDEX.strength)).toBe(2)
    expect(phaseIndexFor(STEP_INDEX.listen)).toBe(3)
    expect(phaseIndexFor(STEP_INDEX.apply)).toBe(3)
  })

  it('stores the step and resumes there before measuring, at Measure after', () => {
    let state = apply(start(), { type: 'next' }, { type: 'next' })
    expect(state.draft.step).toBe('levels')
    expect(resume(state.draft).stepIndex).toBe(STEP_INDEX.levels)

    state = apply(state, { type: 'next' }, { type: 'next' }, { type: 'captureDone' })
    const resumed = resume(state.draft)
    expect(resumed.stepIndex).toBe(STEP_INDEX.measure)
    expect(resumed.draft.points.filter((point) => point.captured)).toHaveLength(1)
  })

  it('keeps the seat anchor in the draft and restores it on resume', () => {
    const next = apply(start(), { type: 'seatAnchor', anchor: { xM: 1.25, yM: -0.5 } })
    expect(next.seatAnchor).toEqual({ xM: 1.25, yM: -0.5 })
    expect(next.draft.seatAnchor).toEqual({ xM: 1.25, yM: -0.5 })
    expect(resume(next.draft).seatAnchor).toEqual({ xM: 1.25, yM: -0.5 })
    expect(resume({ ...next.draft, seatAnchor: { xM: 'x', yM: 2 } }).seatAnchor).toBeNull()
  })
})

describe('saved drafts', () => {
  afterEach(() => window.localStorage.clear())

  it('loads a draft and flags one that cannot resume', () => {
    expect(hasUnresumableDraft()).toBe(false)
    const draft = createDraft({ id: 'survey-kept' })
    window.localStorage.setItem(DRAFT_STORAGE_KEY, JSON.stringify(draft))
    expect(loadSavedDraft()?.id).toBe('survey-kept')
    expect(hasUnresumableDraft()).toBe(false)

    const damagedDrafts = [
      { ...draft, version: 7 },
      { ...draft, points: undefined },
      { ...draft, id: undefined },
      'draft',
    ]
    for (const damaged of damagedDrafts) {
      window.localStorage.setItem(DRAFT_STORAGE_KEY, JSON.stringify(damaged))
      expect(loadSavedDraft()).toBeNull()
      expect(hasUnresumableDraft()).toBe(true)
    }
  })
})
