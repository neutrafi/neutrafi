import { describe, expect, it } from 'vitest'
import {
  BUDGET_BY_ID,
  QUICK_POINTS,
  STEP_INDEX,
  canContinue,
  capturedPoints,
  createDraft,
  createInitialState,
  normalizeDraft,
  phaseIndexFor,
  stepPath,
  surveyPhases,
  surveyReducer,
  type SurveyAction,
  type SurveyState,
} from '@/lib/survey'

const apply = (state: SurveyState, ...actions: SurveyAction[]) =>
  actions.reduce(surveyReducer, state)
const start = (flow?: 'quick' | 'detailed') =>
  surveyReducer(createInitialState(createDraft()), { type: 'start', flow })

describe('survey flow modes', () => {
  it('defaults to Detailed with nine points', () => {
    const state = start()
    expect(state.draft.flow).toBe('detailed')
    expect(state.draft.points).toHaveLength(9)
  })

  it('Quick starts with three positions and the express budget', () => {
    const state = start('quick')
    expect(state.draft.flow).toBe('quick')
    expect(state.draft.budget).toBe('express')
    expect(state.draft.points).toHaveLength(QUICK_POINTS)
    expect(BUDGET_BY_ID.express.points).toBe(3)
  })

  it('Quick skips Anchors, Points, Target and Design', () => {
    const path = stepPath(start('quick').draft)
    expect(path).toEqual([
      STEP_INDEX.setup,
      STEP_INDEX.mic,
      STEP_INDEX.level,
      STEP_INDEX.measure,
      STEP_INDEX.analyze,
      STEP_INDEX.apply,
      STEP_INDEX.verify,
    ])
  })

  it('walks the Quick path with next and back', () => {
    let state = start('quick')
    state = apply(state, { type: 'next' }, { type: 'next' })
    expect(state.stepIndex).toBe(STEP_INDEX.level)
    state = apply(state, { type: 'next' })
    expect(state.stepIndex).toBe(STEP_INDEX.measure)
    state = apply(state, { type: 'back' })
    expect(state.stepIndex).toBe(STEP_INDEX.level)
    state = apply(
      state,
      { type: 'next' },
      { type: 'captureDone' },
      { type: 'captureDone' },
      { type: 'captureDone' },
    )
    expect(capturedPoints(state)).toHaveLength(3)
    state = apply(state, { type: 'finishEarly' }, { type: 'analysisDone' })
    expect(state.stepIndex).toBe(STEP_INDEX.analyze)
    // Analyze to Apply: Target and Design are applied by default.
    state = apply(state, { type: 'designDone' })
    expect(state.design).not.toBeNull()
    state = apply(state, { type: 'next' })
    expect(state.stepIndex).toBe(STEP_INDEX.apply)
    expect(state.draft.targetPreset).toBe('preference')
    expect(canContinue(state)).toBe(false)
    state = apply(state, { type: 'saveProfile' }, { type: 'next' })
    expect(state.stepIndex).toBe(STEP_INDEX.verify)
  })

  it('Detailed visits every step', () => {
    expect(stepPath(start('detailed').draft)).toHaveLength(11)
  })

  it('a phone microphone skips the Mac mic and level steps and needs no timing test', () => {
    let state = start('detailed')
    state = apply(state, { type: 'setSetup', patch: { micSource: 'phone', timingTested: false } })
    expect(stepPath(state.draft)).not.toContain(STEP_INDEX.mic)
    expect(stepPath(state.draft)).not.toContain(STEP_INDEX.level)
    expect(canContinue(state)).toBe(true)
    state = apply(state, { type: 'next' })
    expect(state.stepIndex).toBe(STEP_INDEX.anchors)
  })

  it('maps steps to phases (four in Quick, five in Detailed)', () => {
    expect(surveyPhases('quick')).toHaveLength(4)
    expect(surveyPhases('detailed')).toHaveLength(5)
    expect(phaseIndexFor('quick', STEP_INDEX.apply)).toBe(2)
    expect(phaseIndexFor('detailed', STEP_INDEX.design)).toBe(2)
    expect(phaseIndexFor('detailed', STEP_INDEX.apply)).toBe(3)
  })

  it('persists the flow in the draft and resumes with it', () => {
    let state = start('quick')
    state = apply(
      state,
      { type: 'next' },
      { type: 'next' },
      { type: 'next' },
      { type: 'captureDone' },
    )
    const saved = JSON.parse(JSON.stringify(state.draft))
    const resumed = surveyReducer(createInitialState(createDraft()), {
      type: 'resume',
      draft: saved,
    })
    expect(resumed.draft.flow).toBe('quick')
    expect(resumed.draft.points).toHaveLength(3)
    expect(resumed.stepIndex).toBe(STEP_INDEX.measure)
  })

  it('treats drafts saved before modes existed as Detailed', () => {
    const legacy = JSON.parse(JSON.stringify(createDraft())) as Record<string, unknown>
    delete legacy.flow
    expect(normalizeDraft(legacy as never).flow).toBe('detailed')
    expect(normalizeDraft({ ...(legacy as object), flow: 'bogus' } as never).flow).toBe('detailed')
  })
})
