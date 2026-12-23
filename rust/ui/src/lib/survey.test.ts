import {
  buildAnalysis,
  buildDesign,
  buildVerification,
  createMockSurveyEngine,
  mockRoomCurve,
  mockSpotCurves,
} from '@/lib/mock'
import { describe, expect, it, vi } from 'vitest'
import {
  MAX_SPOTS,
  STEP_INDEX,
  activePoints,
  canContinue,
  capturedPoints,
  continueHint,
  stopRule,
  channelDelayFor,
  createDraft,
  createInitialState,
  spotSpread,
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
    expect(state.level).toBeNull()
  })

  it('blocks Setup until the name is valid', () => {
    let state = started()
    state = apply(state, { type: 'setSetup', patch: { name: '   ' } })
    expect(canContinue(state)).toBe(false)
    state = apply(state, { type: 'setSetup', patch: { name: 'Studio room' } })
    expect(canContinue(state)).toBe(true)
  })

  it('gates Levels on a good reading and Speakers on a finished check', () => {
    let state = apply(started(), { type: 'next' }, { type: 'next' })
    expect(state.stepIndex).toBe(STEP_INDEX.levels)
    state = surveyReducer(state, { type: 'setLevel', level: 'clipping' })
    expect(canContinue(state)).toBe(false)
    state = surveyReducer(state, { type: 'setLevel', level: 'good' })
    expect(canContinue(state)).toBe(true)

    state = apply(started(), { type: 'next' })
    expect(state.stepIndex).toBe(STEP_INDEX.speakers)
    state = surveyReducer(state, { type: 'setSpeakerCheck', check: 'pending' })
    expect(canContinue(state)).toBe(false)
    state = surveyReducer(state, { type: 'setSpeakerCheck', check: 'found' })
    expect(canContinue(state)).toBe(true)
  })

  it('captures suggested spots, changes the suggestion and stops at 5', () => {
    let state = apply(
      started(),
      { type: 'next' },
      { type: 'next' },
      { type: 'setLevel', level: 'good' },
      { type: 'next' },
    )
    expect(state.stepIndex).toBe(STEP_INDEX.area)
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

    state = apply(state, ...Array<SurveyAction>(3).fill({ type: 'captureDone' }))
    expect(stopRule(state).canStop).toBe(false)
    expect(surveyReducer(state, { type: 'finishEarly' }).error).toContain('at least 5 spots')
    expect(surveyReducer(state, { type: 'next' }).stepIndex).toBe(STEP_INDEX.measure)

    state = surveyReducer(state, { type: 'captureDone' })
    expect(stopRule(state)).toMatchObject({ captured: 5, canStop: true, settled: false })
    state = surveyReducer(state, { type: 'finishEarly' })
    expect(state.stepIndex).toBe(STEP_INDEX.results)
    expect(state.busy).toBe('analysis')
    expect(state.draft.finishedEarly).toBe(true)
  })

  it('offers Continue when the analysis reports settled results, and stops at the cap', () => {
    let state = apply(
      started(),
      ...Array<SurveyAction>(2).fill({ type: 'next' }),
      { type: 'setLevel', level: 'good' },
      ...Array<SurveyAction>(2).fill({ type: 'next' }),
      ...Array<SurveyAction>(5).fill({ type: 'captureDone' }),
    )
    const analysis = buildAnalysis(state.draft)
    const room = {
      convergence: { spots: 5, changeDb: 0.2, settled: true, atCap: false },
    } as unknown as NonNullable<typeof analysis.room>
    expect(stopRule({ ...state, analysis: { ...analysis, room } }).settled).toBe(true)
    // Without convergence data the fallback is min 5 / cap 15.
    expect(stopRule(state).settled).toBe(false)
    state = apply(state, ...Array<SurveyAction>(MAX_SPOTS - 5).fill({ type: 'captureDone' }))
    expect(stopRule(state)).toMatchObject({ captured: MAX_SPOTS, atCap: true })
    expect(suggestedPoint(state)).toBeNull()
  })

  it('lays out the seat cluster within 40 cm and the sofa wide', () => {
    const seat = started()
    expect(seat.draft.area).toBe('seat')
    expect(seat.draft.points).toHaveLength(MAX_SPOTS)
    const [centre] = seat.draft.points
    for (const point of seat.draft.points) {
      expect(Math.abs(point.x - centre.x)).toBeLessThanOrEqual(0.4 + 1e-9)
      expect(Math.abs(point.y - centre.y)).toBeLessThanOrEqual(0.4 + 1e-9)
    }
    const sofa = surveyReducer(seat, { type: 'setArea', area: 'sofa' })
    expect(sofa.draft.area).toBe('sofa')
    expect(sofa.draft.points).toHaveLength(MAX_SPOTS)
    expect(
      Math.max(...sofa.draft.points.map((point) => Math.abs(point.x - centre.x))),
    ).toBeGreaterThan(1)
    // Once a spot is measured the layout stays, so recordings keep their spot.
    const measured = surveyReducer(sofa, { type: 'captureDone' })
    expect(surveyReducer(measured, { type: 'setArea', area: 'seat' }).draft.area).toBe('sofa')
  })

  it('refuses to stop below five spots', () => {
    const state = surveyReducer(started(), { type: 'finishEarly' })
    expect(state.error).toContain('at least 5 spots')
    expect(state.stepIndex).toBe(STEP_INDEX.setup)
  })

  it('analyses, designs, saves and verifies end to end', () => {
    let state = apply(
      started(),
      ...Array<SurveyAction>(2).fill({ type: 'next' }),
      { type: 'setLevel', level: 'good' },
      ...Array<SurveyAction>(2).fill({ type: 'next' }),
      ...Array<SurveyAction>(5).fill({ type: 'captureDone' }),
      { type: 'finishEarly' },
    )
    expect(state.stepIndex).toBe(STEP_INDEX.results)
    const analysis = buildAnalysis(state.draft)
    state = surveyReducer(state, { type: 'analysisDone', analysis })
    expect(state.analysis?.captured).toBe(5)
    expect(canContinue(state)).toBe(true)

    state = surveyReducer(state, { type: 'next' })
    expect(state.stepIndex).toBe(STEP_INDEX.target)
    state = surveyReducer(state, { type: 'setTargetPreset', preset: 'flat' })
    expect(state.draft.targetValues.bassDb).toBe(0)
    state = surveyReducer(state, { type: 'next' })
    expect(state.stepIndex).toBe(STEP_INDEX.strength)
    expect(state.draft.correction.strength).toBe('normal')
    expect(canContinue(state)).toBe(false)

    const design = buildDesign(state.draft, analysis)
    state = surveyReducer(state, { type: 'designDone', design })
    expect(state.design?.bands).toBeGreaterThan(0)
    expect(canContinue(state)).toBe(true)
    state = surveyReducer(state, { type: 'next' })
    expect(state.stepIndex).toBe(STEP_INDEX.listen)
    state = surveyReducer(state, { type: 'next' })
    expect(state.stepIndex).toBe(STEP_INDEX.apply)
    expect(state.savedProfile).toBeNull()

    state = surveyReducer(state, { type: 'saveProfile' })
    expect(state.savedProfile?.points).toBe(5)
    expect(state.savedProfile?.curves?.after.length).toBeGreaterThan(0)
    expect(canContinue(state)).toBe(false)
    state = surveyReducer(state, {
      type: 'verificationMeasured',
      verification: buildVerification('pass', {
        rt60S: analysis.rt60S,
      }),
    })
    expect(state.stepIndex).toBe(STEP_INDEX.apply)
    expect(state.verification?.outcome).toBe('pass')
    state = surveyReducer(state, { type: 'acceptVerification' })
    expect(state.accepted).toBe(true)
    expect(state.status).toBe('active')
    expect(state.savedProfile?.rmsDb).toBe(1.4)
    state = surveyReducer(state, { type: 'finishSurvey' })
    expect(state.status).toBe('finished')
  })

  it('keeps at least three active spots', () => {
    let state = apply(
      started(),
      ...Array<SurveyAction>(2).fill({ type: 'next' }),
      { type: 'setLevel', level: 'good' },
      ...Array<SurveyAction>(2).fill({ type: 'next' }),
      ...Array<SurveyAction>(3).fill({ type: 'captureDone' }),
    )
    expect(activePoints(state)).toHaveLength(3)
    const captured = capturedPoints(state)
    state = surveyReducer(state, { type: 'togglePoint', id: captured[0].id })
    expect(activePoints(state)).toHaveLength(3)
    expect(state.error).toContain('At least 3 active spots')
  })

  it('keeps the centre point unskippable', () => {
    const state = surveyReducer(started(), { type: 'skipPoint', id: 'p0' })
    expect(state.error).toContain('centre point')
    expect(state.draft.points[0].skipped).toBe(false)
  })
})

describe('survey mock data', () => {
  it('builds a designed correction with safety and abstention', () => {
    const draft = createDraft()
    const analysis = buildAnalysis(draft)
    const design = buildDesign(draft, analysis)
    expect(design.bands).toBeGreaterThanOrEqual(10)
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

  it('spreads one standard deviation either side of the mean across spots', () => {
    const flat = (db: number) => [
      { hz: 100, db },
      { hz: 1000, db: 0 },
    ]
    const spread = spotSpread([flat(-2), flat(2)])
    expect(spread?.low).toEqual([
      { hz: 100, db: -2 },
      { hz: 1000, db: 0 },
    ])
    expect(spread?.high[0]).toEqual({ hz: 100, db: 2 })
    expect(spotSpread([flat(1)])).toBeNull()
  })

  it('draws one mock curve per captured spot', () => {
    const draft = createDraft()
    const spots = mockSpotCurves(['p0', 'p1'])
    expect(spots.map((spot) => spot.pointId)).toEqual(['p0', 'p1'])
    expect(spots[0].magnitude).toHaveLength(mockRoomCurve('average').length)
    expect(spots[0].magnitude).not.toEqual(spots[1].magnitude)
    expect(buildAnalysis(draft).spots).toHaveLength(capturedPoints({ draft } as SurveyState).length)
  })

  it('exposes a room curve for every chart series', () => {
    expect(mockRoomCurve('measured-left')).toHaveLength(mockRoomCurve('target').length)
    expect(mockRoomCurve('after').length).toBe(mockRoomCurve('before').length)
  })
})

describe('compare target', () => {
  it('keeps the design when only the compared card changes', () => {
    const state = { ...started(), design: buildDesign(createDraft(), buildAnalysis(createDraft())) }
    const next = surveyReducer(state, { type: 'setCompareTarget', choice: 'none' })
    expect(next.draft.compareTarget).toBe('none')
    expect(next.design).toBe(state.design)
  })
})

describe('a room saved by Apply', () => {
  it('is saved again once other settings made another filter', () => {
    const draft = createDraft()
    const design = buildDesign(draft, buildAnalysis(draft))
    const saved = apply(started(), { type: 'designDone', design }, { type: 'saveProfile' })
    expect(apply(saved, { type: 'back' }, { type: 'next' }).savedProfile).not.toBeNull()

    const changed = apply(saved, { type: 'setCorrection', patch: { amount: 0.5 } })
    expect(changed.savedProfile).toBeNull()
  })
})

describe('output channel swap', () => {
  it('swaps the survey left/right output channels and swaps back', () => {
    let state = started()
    expect(state.draft.setup.outputSwapped ?? false).toBe(false)
    state = surveyReducer(state, { type: 'swapOutputChannels' })
    expect(state.draft.setup.outputSwapped).toBe(true)
    state = surveyReducer(state, { type: 'swapOutputChannels' })
    expect(state.draft.setup.outputSwapped).toBe(false)
  })

  it('follows the phone flow hint on the speakers step', () => {
    let state = apply(started(), { type: 'setSetup', patch: { micSource: 'phone' } })
    state = surveyReducer(state, { type: 'phonePaired' })
    state = apply(state, { type: 'next' })
    expect(state.stepIndex).toBe(STEP_INDEX.speakers)
    expect(canContinue(state)).toBe(true)
    state = surveyReducer(state, { type: 'setSpeakerCheck', check: 'pending' })
    expect(canContinue(state)).toBe(false)
    expect(continueHint(state)).toBe('Waiting for both speakers.')
  })
})

describe('mock survey engine', () => {
  it('skips verification for the demo room and finishes on All set', async () => {
    const engine = createMockSurveyEngine({ persist: false })
    await engine.startDemo()
    for (let step = 0; step < 4; step += 1) engine.next()
    expect(engine.getState().stepIndex).toBe(STEP_INDEX.apply)
    await engine.saveAndVerify()
    const state = engine.getState()
    expect(state.demo).toBe(true)
    expect(state.verification).toBeNull()
    expect(state.accepted).toBe(true)
    expect(continueHint(state)).toBeNull()
    expect(state.status).toBe('active')
    engine.dispose()
  })

  it('simulates a level check and analysis progress', async () => {
    vi.useFakeTimers()
    try {
      const engine = createMockSurveyEngine({ tickMs: 10, ticks: 2, persist: false })
      engine.startSurvey()
      const levelPromise = engine.checkLevel()
      await vi.advanceTimersByTimeAsync(40)
      await levelPromise
      expect(engine.getState().level?.state).toBe('good')
      expect(engine.getState().busy).toBeNull()

      for (let index = 0; index < 3; index += 1) engine.next()
      expect(engine.getState().stepIndex).toBe(STEP_INDEX.area)
      engine.next()
      for (let point = 0; point < 5; point += 1) {
        const capture = engine.capturePoint()
        await vi.advanceTimersByTimeAsync(40)
        await capture
      }
      expect(engine.getState().draft.points.filter((point) => point.captured)).toHaveLength(5)
      engine.finishEarly()
      expect(engine.getState().busy).toBe('analysis')
      await vi.advanceTimersByTimeAsync(40)
      expect(engine.getState().analysis).not.toBeNull()

      engine.next()
      expect(engine.getState().stepIndex).toBe(STEP_INDEX.target)
      engine.next()
      expect(engine.getState().stepIndex).toBe(STEP_INDEX.strength)
      const design = engine.designCorrection()
      await vi.advanceTimersByTimeAsync(40)
      await design
      const first = engine.getState().design
      expect(first).not.toBeNull()
      // A change, also one from the phone, drops the filter and designs the next.
      engine.setCorrection({ amount: 0.5 })
      expect(engine.getState()).toMatchObject({ design: null, busy: 'design' })
      await vi.advanceTimersByTimeAsync(40)
      expect(engine.getState().design).not.toBeNull()
      engine.next()
      engine.next()
      expect(engine.getState().stepIndex).toBe(STEP_INDEX.apply)
      engine.saveAndVerify()
      await vi.advanceTimersByTimeAsync(40)
      expect(engine.getState().stepIndex).toBe(STEP_INDEX.apply)
      expect(engine.getState().verification?.outcome).toBe('pass')
      engine.dispose()
    } finally {
      vi.useRealTimers()
    }
  })
})
