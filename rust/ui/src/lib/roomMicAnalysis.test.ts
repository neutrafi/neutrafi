import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import type * as Api from './api'
import { call } from './api'
import { measurementClient } from './measureApi'
import { addMic } from './micLibrary'
import { createSurveyEngine, roomRedesign, verifyPosition } from './roomApi'
import { adaptDesign } from './roomApiAdapt'
import { createDraft, type SurveyDraft } from './survey'
import { normalizeRoomTarget } from './roomTargets'
import { doneFor } from '@/test/measureDone'

vi.mock('./api', async (original) => {
  const actual = await original<typeof Api>()
  return { ...actual, call: vi.fn(actual.call) }
})

const FILE = '20 1.0\n1000 0.0\n20000 -2.0\n'
const OTHER = '20 9.0\n1000 0.0\n20000 9.0\n'

/** The calibration text every analysis received. */
function analysedWith(): unknown[] {
  return vi
    .mocked(call)
    .mock.calls.filter(([command]) => command === 'room_analyze_captures')
    .map(([, args]) => args?.micText)
}

function savedFile(text: string) {
  return {
    model: 'UMIK-1',
    serial: null,
    orientation: 90 as const,
    sensitivityDb: null,
    range: '20–20000 Hz',
    points: 3,
    fileName: 'mic.txt',
    calibrationText: text,
  }
}

/** The draft of a survey whose first spot was measured with `mic.txt`. */
async function measuredSurvey() {
  const engine = createSurveyEngine({ persist: false, initialDraft: createDraft() })
  await engine.importMic(FILE, 'mic.txt')
  await engine.capturePoint()
  return engine
}

async function verify(draft: SurveyDraft) {
  const design = adaptDesign(await roomRedesign('room-test', normalizeRoomTarget()), draft)
  await verifyPosition(draft, design)
}

describe('the calibration file in the analysis', () => {
  beforeEach(() => {
    localStorage.clear()
    vi.spyOn(measurementClient, 'capture').mockImplementation(async (request) => doneFor(request))
  })
  afterEach(() => vi.mocked(call).mockClear())

  it('goes with the captures of a survey', async () => {
    const engine = await measuredSurvey()
    await engine.analyze()
    expect(engine.getState().error).toBeNull()
    expect(analysedWith()).toEqual([FILE])
  })

  it('goes with the sweep that checks the result', async () => {
    const engine = await measuredSurvey()
    await verify(engine.getState().draft)
    expect(analysedWith()).toEqual([FILE])
  })

  it('stays the survey’s own file when the library holds another of that name', async () => {
    addMic(savedFile(OTHER))
    const engine = await measuredSurvey()
    // A resumed survey starts from the stored draft alone.
    await verify(JSON.parse(JSON.stringify(engine.getState().draft)) as SurveyDraft)
    expect(analysedWith()).toEqual([FILE])
  })

  it('is not replaced by a file that could not be read', async () => {
    const engine = await measuredSurvey()
    expect(await engine.importMic('no numbers here', 'notes.txt')).toBe(false)
    engine.dismissError()
    await engine.analyze()
    expect(analysedWith()).toEqual([FILE])
  })

  it('is left out for a mic without one', async () => {
    const engine = await measuredSurvey()
    engine.setMic('native', 0)
    await engine.analyze()
    expect(analysedWith()).toEqual([null])
  })

  it('stops the analysis when a draft names a file that is gone', async () => {
    const engine = await measuredSurvey()
    const draft = engine.getState().draft
    const older = { ...draft, importedMic: { ...draft.importedMic!, calibrationText: undefined } }
    await expect(verify(older)).rejects.toMatchObject({ code: 'room.mic.missing' })
    addMic(savedFile(FILE))
    await verify(older)
    expect(analysedWith()).toEqual([FILE])
  })
})
