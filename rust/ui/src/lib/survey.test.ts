import { describe, expect, it, vi } from 'vitest'
import {
  BUDGET_BY_ID,
  STEP_INDEX,
  activePoints,
  buildAnalysis,
  buildDesign,
  buildVerification,
  canContinue,
  capturedPoints,
  channelDelayFor,
  createDraft,
  createInitialState,
  createMockSurveyEngine,
  mockRoomCurve,
  suggestedPoint,
  surveyReducer,
  type SurveyAction,
  type SurveyState,
} from '@/lib/survey'

function apply(state: SurveyState, ...actions: SurveyAction[]): SurveyState {
  return actions.reduce(surveyReducer, state)
}

function started(): SurveyState {
  return surveyReducer(createInitialState(createDraft()), { type: 'start' })
}

describe('arrival alignment', () => {
  it('defaults on for measurable differences and follows the toggle', () => {
    expect(channelDelayFor(-1.2, null)).toEqual({ left: 1.2, right: 0 })
    expect(channelDelayFor(1.2, true)).toEqual({ left: 0, right: 1.2 })
    expect(channelDelayFor(1.2, false)).toEqual({ left: 0, right: 0 })
    expect(channelDelayFor(0.1, null)).toEqual({ left: 0, right: 0 })
    expect(channelDelayFor(20, null)).toEqual({ left: 0, right: 0 })
    expect(channelDelayFor(21, true)).toEqual({ left: 0, right: 0 })
    const state = surveyReducer(started(), {
      type: 'setCorrection',
      patch: { alignArrival: false },
    })
    expect(state.draft.correction.alignArrival).toBe(false)
  })
})

describe('survey state machine', () => {
  it('starts active on Setup', () => {
    const state = started()
    expect(state.status).toBe('active')
    expect(state.stepIndex).toBe(STEP_INDEX.setup)
    expect(capturedPoints(state)).toHaveLength(0)
  })

  it('blocks Setup until name, input, output and timing are valid', () => {
    let state = started()
    state = apply(state, { type: 'setSetup', patch: { name: '   ' } })
    expect(canContinue(state)).toBe(false)
    state = apply(state, { type: 'setSetup', patch: { name: 'Studio room' } })
    expect(canContinue(state)).toBe(true)
    state = apply(state, { type: 'setSetup', patch: { timingTested: false } })
    expect(canContinue(state)).toBe(false)
    state = apply(state, { type: 'setSetup', patch: { timingTested: true } })
    expect(canContinue(state)).toBe(true)
  })

  it('gates Level on a good reading and Anchors on two points', () => {
    let state = apply(started(), { type: 'next' }, { type: 'next' })
    state = surveyReducer(state, { type: 'setLevel', level: 'clipping' })
    expect(canContinue(state)).toBe(false)
    state = surveyReducer(state, { type: 'setLevel', level: 'good' })
    expect(canContinue(state)).toBe(true)

    state = apply(started(), { type: 'next' }, { type: 'next' }, { type: 'next' })
    state = surveyReducer(state, { type: 'toggleAnchor', id: 'right' })
    expect(canContinue(state)).toBe(false)
    state = surveyReducer(state, { type: 'toggleAnchor', id: 'right' })
    expect(canContinue(state)).toBe(true)
  })

  it('captures suggested points, changes the suggestion and finishes early at 3', () => {
    let state = apply(
      started(),
      { type: 'next' },
      { type: 'next' },
      { type: 'next' },
      { type: 'next' },
    )
    expect(state.stepIndex).toBe(STEP_INDEX.points)
    const first = suggestedPoint(state)
    expect(first?.label).toBe('1')

    state = surveyReducer(state, { type: 'next' })
    expect(state.stepIndex).toBe(STEP_INDEX.measure)
    state = apply(
      state,
      { type: 'beginCapture' },
      { type: 'captureProgress', progress: 50 },
      { type: 'captureDone' },
    )
    expect(capturedPoints(state)).toHaveLength(1)
    expect(state.lastCapture?.accepted).toBe(true)
    expect(suggestedPoint(state)?.label).toBe('2')

    state = apply(state, { type: 'captureDone' }, { type: 'captureDone' })
    expect(capturedPoints(state)).toHaveLength(3)
    state = surveyReducer(state, { type: 'finishEarly' })
    expect(state.stepIndex).toBe(STEP_INDEX.analyze)
    expect(state.busy).toBe('analysis')
    expect(state.draft.finishedEarly).toBe(true)
  })

  it('refuses to finish early below three points', () => {
    const state = surveyReducer(started(), { type: 'finishEarly' })
    expect(state.error).toContain('At least 3 points')
    expect(state.stepIndex).toBe(STEP_INDEX.setup)
  })

  it('analyses, designs, saves and verifies end to end', () => {
    let state = surveyReducer(started(), { type: 'setBudget', budget: 'quick' })
    expect(state.draft.points).toHaveLength(BUDGET_BY_ID.quick.points)
    state = apply(
      started(),
      { type: 'next' },
      { type: 'next' },
      { type: 'next' },
      { type: 'next' },
      { type: 'next' },
      { type: 'captureDone' },
      { type: 'captureDone' },
      { type: 'captureDone' },
      { type: 'finishEarly' },
    )
    expect(state.stepIndex).toBe(STEP_INDEX.analyze)
    state = surveyReducer(state, { type: 'analysisDone' })
    expect(state.analysis?.captured).toBe(3)
    expect(canContinue(state)).toBe(true)

    state = surveyReducer(state, { type: 'next' })
    expect(state.stepIndex).toBe(STEP_INDEX.target)
    state = surveyReducer(state, { type: 'setTargetPreset', preset: 'flat' })
    expect(state.draft.targetValues.bassDb).toBe(0)
    state = surveyReducer(state, { type: 'next' })
    expect(state.stepIndex).toBe(STEP_INDEX.design)
    expect(canContinue(state)).toBe(false)

    state = surveyReducer(state, { type: 'designDone' })
    expect(state.design?.bands).toBeGreaterThan(0)
    expect(canContinue(state)).toBe(true)
    state = surveyReducer(state, { type: 'next' })
    expect(state.stepIndex).toBe(STEP_INDEX.apply)
    expect(state.savedProfile).toBeNull()

    state = surveyReducer(state, { type: 'saveProfile' })
    expect(state.savedProfile?.points).toBe(3)
    expect(state.savedProfile?.curves?.after.length).toBeGreaterThan(0)
    expect(canContinue(state)).toBe(true)
    state = surveyReducer(state, { type: 'next' })
    expect(state.stepIndex).toBe(STEP_INDEX.verify)
    state = surveyReducer(state, { type: 'verifyDone' })
    expect(state.verification?.outcome).toBe('pass')
    state = surveyReducer(state, { type: 'acceptVerification' })
    expect(state.status).toBe('finished')
    expect(state.savedProfile?.rmsDb).toBe(1.4)
  })

  it('keeps at least three active points', () => {
    let state = apply(
      started(),
      { type: 'next' },
      { type: 'next' },
      { type: 'next' },
      { type: 'next' },
      { type: 'next' },
      { type: 'captureDone' },
      { type: 'captureDone' },
      { type: 'captureDone' },
    )
    expect(activePoints(state)).toHaveLength(3)
    const captured = capturedPoints(state)
    state = surveyReducer(state, { type: 'togglePoint', id: captured[0].id })
    expect(activePoints(state)).toHaveLength(3)
    expect(state.error).toContain('At least 3 active points')
  })

  it('keeps the centre point unskippable', () => {
    const state = surveyReducer(started(), { type: 'skipPoint', id: 'p0' })
    expect(state.error).toContain('centre point')
    expect(state.draft.points[0].skipped).toBe(false)
  })
})

describe('survey mock data', () => {
  it('builds a designed correction with latency, safety and abstention', () => {
    const draft = createDraft()
    const analysis = buildAnalysis(draft)
    const design = buildDesign(draft, analysis)
    expect(design.bands).toBeGreaterThanOrEqual(10)
    expect(design.latencyMs).toBeCloseTo(2.1, 1)
    expect(design.safetyGainDb).toBeLessThan(0)
    expect(design.target.length).toBeGreaterThan(10)
    expect(design.after.length).toBe(design.before.length)
  })

  it('builds pass, marginal and fail verification scorecards', () => {
    expect(buildVerification('pass').outcome).toBe('pass')
    expect(buildVerification('marginal').rmsAfterDb).toBeGreaterThan(
      buildVerification('pass').rmsAfterDb,
    )
    expect(buildVerification('fail').rows[0].state).toBe('fail')
  })

  it('exposes a room curve for every chart series', () => {
    expect(mockRoomCurve('measured-left')).toHaveLength(mockRoomCurve('target').length)
    expect(mockRoomCurve('after').length).toBe(mockRoomCurve('before').length)
  })
})

describe('mock survey engine', () => {
  it('simulates a level check and analysis progress', async () => {
    vi.useFakeTimers()
    try {
      const engine = createMockSurveyEngine({ tickMs: 10, ticks: 2, persist: false })
      engine.startSurvey()
      const levelPromise = engine.checkLevel()
      await vi.advanceTimersByTimeAsync(40)
      await levelPromise
      expect(engine.getState().level.state).toBe('good')
      expect(engine.getState().busy).toBeNull()

      for (let index = 0; index < 4; index += 1) engine.next()
      expect(engine.getState().stepIndex).toBe(STEP_INDEX.points)
      engine.next()
      for (let point = 0; point < 3; point += 1) {
        const capture = engine.capturePoint()
        await vi.advanceTimersByTimeAsync(40)
        await capture
      }
      expect(engine.getState().draft.points.filter((point) => point.captured)).toHaveLength(3)
      engine.finishEarly()
      expect(engine.getState().busy).toBe('analysis')
      await vi.advanceTimersByTimeAsync(40)
      expect(engine.getState().analysis).not.toBeNull()

      engine.next()
      expect(engine.getState().stepIndex).toBe(STEP_INDEX.target)
      engine.next()
      expect(engine.getState().stepIndex).toBe(STEP_INDEX.design)
      const design = engine.designCorrection()
      await vi.advanceTimersByTimeAsync(40)
      await design
      engine.next()
      expect(engine.getState().stepIndex).toBe(STEP_INDEX.apply)
      engine.saveAndVerify()
      await vi.advanceTimersByTimeAsync(40)
      expect(engine.getState().stepIndex).toBe(STEP_INDEX.verify)
      expect(engine.getState().verification?.outcome).toBe('pass')
      engine.dispose()
    } finally {
      vi.useRealTimers()
    }
  })
})
