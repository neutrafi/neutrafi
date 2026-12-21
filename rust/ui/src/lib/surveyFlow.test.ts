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
  migrateDraft,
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
    draft: migrateDraft(JSON.parse(JSON.stringify(draft))),
  })

/** A draft as version 1 of the wizard stored it. */
function v1Draft(overrides: Record<string, unknown> = {}): Record<string, unknown> {
  const current = JSON.parse(JSON.stringify(createDraft({ id: 'survey-v1' }))) as Record<
    string,
    unknown
  >
  delete current.area
  delete current.step
  const correction = current.correction as Record<string, unknown>
  delete correction.strength
  return {
    ...current,
    version: 1,
    budget: 'standard',
    flow: 'detailed',
    correction: { ...correction, boostLfDb: 6, boostHfDb: 3 },
    ...overrides,
  }
}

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

  it('keeps mock devices when a browser preview draft is migrated', () => {
    const migrated = migrateDraft(createDraft())
    expect(migrated?.setup.inputUid).toBe('mock-umik-1')
    expect(migrated?.setup.outputUid).toBe('mock-system-output')
  })

  it('blocks setup with the system reason when measurement is unavailable', () => {
    const state = start()
    expect(continueHint(state, false)).toBe(ROOM_MEASUREMENT_UNAVAILABLE)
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

describe('draft version 2 migration', () => {
  it('resumes a version-1 draft with its spots and captures', () => {
    const old = v1Draft()
    const points = (old.points as Array<Record<string, unknown>>).map((point, index) =>
      index < 2 ? { ...point, captured: true, channels: { left: true, right: true } } : point,
    )
    const migrated = migrateDraft({ ...old, points })
    expect(migrated).not.toBeNull()
    expect(migrated).toMatchObject({ version: 2, id: 'survey-v1', area: 'sofa' })
    expect(migrated).not.toHaveProperty('budget')
    expect(migrated).not.toHaveProperty('flow')
    expect(migrated?.correction).toMatchObject({ strength: 'normal', boostLfDb: 6 })
    expect(migrated?.points.filter((point) => point.captured).map((point) => point.id)).toEqual([
      'p0',
      'p1',
    ])
    expect(resume({ ...old, points }).stepIndex).toBe(STEP_INDEX.measure)
  })

  it('maps every version-1 step onto the new steps', () => {
    const map: Record<string, string> = {
      setup: 'setup',
      mic: 'setup',
      level: 'levels',
      anchors: 'speakers',
      points: 'area',
      measure: 'measure',
      analyze: 'results',
      target: 'target',
      design: 'strength',
      apply: 'apply',
      verify: 'apply',
    }
    for (const [from, to] of Object.entries(map)) {
      expect(migrateDraft(v1Draft({ step: from }))?.step).toBe(to)
    }
    // A step saved past Measure reopens at the start when nothing was captured.
    expect(resume(v1Draft({ step: 'anchors' })).stepIndex).toBe(STEP_INDEX.speakers)
    expect(resume(v1Draft({ step: 'design' })).stepIndex).toBe(STEP_INDEX.setup)
  })

  it('offers a restart for drafts that cannot map', () => {
    expect(migrateDraft(v1Draft({ step: 'calibrate' }))).toBeNull()
    expect(migrateDraft(v1Draft({ step: 'toString' }))).toBeNull()
    expect(migrateDraft({ ...v1Draft(), version: 7 })).toBeNull()
    expect(migrateDraft({ version: 1 })).toBeNull()
    expect(migrateDraft(null)).toBeNull()
  })

  describe('saved drafts', () => {
    afterEach(() => window.localStorage.clear())

    it('loads a version-1 draft and flags one that cannot resume', () => {
      window.localStorage.setItem(DRAFT_STORAGE_KEY, JSON.stringify(v1Draft()))
      expect(loadSavedDraft()?.version).toBe(2)
      expect(hasUnresumableDraft()).toBe(false)

      window.localStorage.setItem(DRAFT_STORAGE_KEY, JSON.stringify(v1Draft({ step: 'nope' })))
      expect(loadSavedDraft()).toBeNull()
      expect(hasUnresumableDraft()).toBe(true)
    })
  })
})
