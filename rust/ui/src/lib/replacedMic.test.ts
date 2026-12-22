import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { followPhone } from '@/hooks/usePhoneSurveySession'
import type * as Api from './api'
import * as api from './api'
import { call } from './api'
import { measurementClient } from './measureApi'
import { MOCK_INPUT_DEVICES } from './mock/measure'
import { createSurveyEngine } from './roomApi'
import { micFor } from './roomApiSurvey'
import {
  capturedPoints,
  continueHint,
  createDraft,
  replacedDeviceHold,
  STEP_INDEX,
  type SurveyEngine,
} from './survey'
import { surveyReducer } from './survey/reducer'
import { micFileNeeded } from './survey/surveyMic'
import { isMeasuredTwice } from './takeCheck'
import { doneFor } from '@/test/measureDone'

vi.mock('./api', async (original) => {
  const actual = await original<typeof Api>()
  return { ...actual, call: vi.fn(actual.call) }
})

const FIRST = '20 1.0\n1000 0.0\n20000 -2.0\n'
const SECOND = '20 9.0\n1000 0.0\n20000 9.0\n'

/** The files the last analysis received. */
function analysedWith() {
  const calls = vi
    .mocked(call)
    .mock.calls.filter(([command]) => command === 'room_analyze_captures')
  const args = calls.at(-1)?.[1]
  return { micText: args?.micText, earlierMicTexts: args?.earlierMicTexts }
}

const spots = (engine: SurveyEngine) => capturedPoints(engine.getState()).length

/** A survey with its seat measured by the first mic, which has a file. */
async function seatMeasured() {
  const base = createDraft()
  const setup = { ...base.setup, input: 'UMIK-1', inputUid: 'mock-umik-1' }
  const initialDraft = { ...base, setup, step: 'measure' as const }
  const engine = createSurveyEngine({ persist: false, initialDraft })
  engine.resumeSurvey()
  await vi.waitFor(() => expect(engine.getState().busy).toBeNull())
  await engine.importMic(FIRST, 'first.txt')
  await engine.capturePoint()
  expect(spots(engine)).toBe(1)
  return engine
}

/** The poll of the phone survey while these phones are connected. */
const joins = (engine: SurveyEngine, ...connectedDeviceIds: string[]) =>
  followPhone(engine, { phoneConnected: true, remote: { connectedDeviceIds } })

/** A survey with its seat measured by a phone with a file; two connected ids name no phone. */
async function seatMeasuredByPhone(...connected: string[]) {
  const base = createDraft()
  const setup = { ...base.setup, micSource: 'phone' as const }
  const initialDraft = { ...base, setup, step: 'measure' as const }
  const engine = createSurveyEngine({ persist: false, initialDraft })
  engine.resumeSurvey()
  await vi.waitFor(() => expect(engine.getState().busy).toBeNull())
  joins(engine, ...connected)
  await engine.importMic(FIRST, 'first.txt')
  await engine.capturePoint()
  expect(spots(engine)).toBe(1)
  return engine
}

/** Runs the level check and returns to the spots. */
function checkLevel(engine: SurveyEngine) {
  engine.goToStep(STEP_INDEX.levels)
  engine.setLevelState('good')
  engine.next()
  engine.next()
  expect(engine.getState().stepIndex).toBe(STEP_INDEX.measure)
}

describe('a microphone replaced during the survey', () => {
  beforeEach(() => {
    localStorage.clear()
    vi.spyOn(measurementClient, 'capture').mockImplementation(async (request) => doneFor(request))
  })

  afterEach(() => vi.restoreAllMocks())

  it('waits for its own file, and each spot keeps the file of its mic', async () => {
    const engine = await seatMeasured()
    const { id, points } = engine.getState().draft
    engine.setInput('mock-volt-2')
    expect(engine.getState().draft.importedMic).toBeNull()
    expect(micFileNeeded(engine.getState().draft)).toBe(true)
    await engine.capturePoint()
    expect(spots(engine)).toBe(1)

    await engine.importMic(SECOND, 'second.txt')
    checkLevel(engine)
    await engine.capturePoint()
    expect(spots(engine)).toBe(2)
    await engine.analyze()
    expect(analysedWith()).toEqual({
      micText: SECOND,
      earlierMicTexts: {
        [`${id}/${points[0].id}/left`]: FIRST,
        [`${id}/${points[0].id}/right`]: FIRST,
      },
    })
    // The saved room names the mic that measured the seat.
    expect(micFor(engine.getState().draft)).toMatchObject({ calibrationText: FIRST })
  })

  it('waits for its own level check', async () => {
    const engine = await seatMeasured()
    engine.setInput('mock-volt-2')
    engine.setSetup({ flatMicFor: 'mock-volt-2' })
    await engine.capturePoint()
    expect(spots(engine)).toBe(1)
    expect(replacedDeviceHold(engine.getState())).toBe(
      'Check the level of the new microphone first.',
    )
    // A survey closed now still asks when it is opened again.
    const later = createSurveyEngine({ persist: false, initialDraft: engine.getState().draft })
    later.resumeSurvey()
    expect(replacedDeviceHold(later.getState())).not.toBeNull()

    engine.goToStep(STEP_INDEX.levels)
    expect(continueHint(engine.getState())).toBe('Get a good level before continuing.')
    checkLevel(engine)
    await engine.capturePoint()
    expect(spots(engine)).toBe(2)
    // Each later change of microphone asks again.
    engine.setInput('mock-umik-1')
    expect(replacedDeviceHold(engine.getState())).toBe(
      'Check the level of the new microphone first.',
    )
  })

  it('needs no new level check when the first mic returns before one', async () => {
    const engine = await seatMeasured()
    engine.setInput('mock-volt-2')
    engine.setInput('mock-umik-1')
    expect(replacedDeviceHold(engine.getState())).toBeNull()
  })

  it('never uses the level read with the mic before it', async () => {
    const engine = await seatMeasured()
    engine.goToStep(STEP_INDEX.levels)
    engine.setLevelState('good')
    expect(continueHint(engine.getState())).toBeNull()
    engine.setInput('mock-volt-2')
    expect(continueHint(engine.getState())).toBe('Get a good level before continuing.')
  })

  it('can go on without a file, by choice', async () => {
    const engine = await seatMeasured()
    engine.setInput('mock-volt-2')
    engine.setSetup({ flatMicFor: 'mock-volt-2' })
    checkLevel(engine)
    await engine.capturePoint()
    expect(spots(engine)).toBe(2)
    await engine.analyze()
    expect(analysedWith().micText).toBeNull()
    expect(Object.values(analysedWith().earlierMicTexts as object)).toEqual([FIRST, FIRST])
  })

  it('is measured at the sample rate of the spots before it', async () => {
    const [umik, volt] = MOCK_INPUT_DEVICES
    vi.spyOn(measurementClient, 'listInputs').mockResolvedValue([
      umik,
      { ...volt, nominalSampleRate: 96_000 },
    ])
    const engine = await seatMeasured()
    await engine.loadDevices()
    engine.setInput('mock-volt-2')
    expect(engine.getState().draft.setup.sampleRate).toBe(48_000)
  })

  it('gets its file back when it returns', async () => {
    const engine = await seatMeasured()
    engine.setInput('mock-volt-2')
    engine.setInput('mock-umik-1')
    expect(engine.getState().draft.importedMic?.calibrationText).toBe(FIRST)
    expect(micFileNeeded(engine.getState().draft)).toBe(false)
    await engine.analyze()
    expect(analysedWith()).toEqual({ micText: FIRST, earlierMicTexts: {} })
  })

  it('never shares a spot with the mic before it', async () => {
    const engine = await seatMeasured()
    const seat = engine.getState().draft.points[0].id
    const half = surveyReducer(engine.getState(), {
      type: 'captureChannelDone',
      pointId: engine.getState().draft.points[1].id,
      channel: 'left',
    })
    const swapped = surveyReducer(half, { type: 'setSetup', patch: { inputUid: 'mock-volt-2' } })
    expect(swapped.draft.points[1].channels).toEqual({})

    engine.setInput('mock-volt-2')
    engine.setSetup({ flatMicFor: 'mock-volt-2' })
    checkLevel(engine)
    vi.mocked(measurementClient.capture).mockClear()
    await engine.retryPoint(seat, 'left')
    expect(
      vi.mocked(measurementClient.capture).mock.calls.map(([request]) => request.capture?.channel),
    ).toEqual(['left', 'right'])
    await engine.analyze()
    expect(analysedWith()).toEqual({ micText: null, earlierMicTexts: {} })
  })
})

describe('a phone replaced during the survey', () => {
  beforeEach(() => {
    localStorage.clear()
    vi.spyOn(api, 'remoteSurveyCapture').mockImplementation(async (request) =>
      doneFor({ capture: { ...request, surveyId: request.draftId } } as never),
    )
  })

  afterEach(() => vi.restoreAllMocks())

  it('waits for its own file, and each spot keeps the file of its phone', async () => {
    const engine = await seatMeasuredByPhone('phone-a')
    const { id, points } = engine.getState().draft
    joins(engine, 'phone-b')
    expect(engine.getState().draft.importedMic).toBeNull()
    expect(replacedDeviceHold(engine.getState())).toBe(
      'Choose the calibration file of the new microphone first.',
    )
    await engine.capturePoint()
    expect(spots(engine)).toBe(1)

    await engine.importMic(SECOND, 'second.txt')
    checkLevel(engine)
    await engine.capturePoint()
    expect(spots(engine)).toBe(2)
    await engine.analyze()
    expect(analysedWith()).toEqual({
      micText: SECOND,
      earlierMicTexts: {
        [`${id}/${points[0].id}/left`]: FIRST,
        [`${id}/${points[0].id}/right`]: FIRST,
      },
    })
  })

  it('gets its file back when it returns, also after a restart', async () => {
    const engine = await seatMeasuredByPhone('phone-a')
    joins(engine, 'phone-b')
    const later = createSurveyEngine({ persist: false, initialDraft: engine.getState().draft })
    later.resumeSurvey()
    expect(micFileNeeded(later.getState().draft)).toBe(true)
    joins(later, 'phone-a')
    expect(later.getState().draft.importedMic?.calibrationText).toBe(FIRST)
    expect(replacedDeviceHold(later.getState())).toBeNull()
  })

  it('is the same phone when it only gives its id later', async () => {
    const engine = await seatMeasuredByPhone('phone-a', 'phone-b')
    joins(engine, 'phone-a')
    const { draft } = engine.getState()
    expect(draft.importedMic?.calibrationText).toBe(FIRST)
    expect(isMeasuredTwice(draft, draft.points[1])).toBe(false)
    expect(replacedDeviceHold(engine.getState())).toBeNull()

    joins(engine, 'phone-b')
    expect(micFileNeeded(engine.getState().draft)).toBe(true)
    await engine.analyze()
    expect(analysedWith().micText).toBeNull()
    expect(Object.values(analysedWith().earlierMicTexts as object)).toEqual([FIRST, FIRST])
  })

  it('is asked for its file when it takes over from a wired microphone', async () => {
    const engine = await seatMeasured()
    engine.setSetup({ micSource: 'phone' })
    expect(micFileNeeded(engine.getState().draft)).toBe(true)
    engine.setSetup({ flatMicFor: 'phone' })
    joins(engine, 'phone-a')
    expect(micFileNeeded(engine.getState().draft)).toBe(false)
  })
})
