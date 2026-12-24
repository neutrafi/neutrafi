import { afterEach, describe, expect, it, vi } from 'vitest'
import { createDraft } from '@/lib/survey'
import { doneFor } from '@/test/measureDone'
import type { ResponsePoint } from '@/types'
import { measurementClient } from './measureApi'
import { adaptDesign } from './roomApiAdapt'
import * as api from './api'
import { newSound } from './outputView'
import * as outputsApi from './outputsApi'
import * as soundsApi from './soundsApi'
import { cancelSurveyCapture, createSurveyEngine, roomRedesign, verifyPosition } from './roomApi'
import { measurePreviousFilter } from './roomApiSurvey'
import * as roomApiRoom from './roomApiRoom'

const target = {
  preset: 'livingRoomWarm',
  adaptiveSlopeDbPerOct: -0.7,
  fineTune: { bassDb: 0, trebleDb: 0 },
  nightAmount: 0,
  dialogue: false,
} as const

const analyze = roomApiRoom.roomAnalyzeCaptures

/** `curve` moved away from the target by `db`. */
const off = (curve: ResponsePoint[], db: number) =>
  curve.map((point) => ({ hz: point.hz, db: point.db + db }))

/** The room is 5 dB off at the seat and 3 dB off averaged over every spot. */
async function check(measuredAfterDb: number, seatId?: string, previousDb?: number) {
  const draft = createDraft()
  const room = await roomRedesign('room-test', target)
  const design = adaptDesign(
    {
      ...room,
      measured: off(room.target, 3),
      deviationBefore: { ...room.deviationBefore, rms100To300Db: 3 },
      seat: seatId
        ? { pointId: seatId, left: off(room.target, 4), right: off(room.target, 6) }
        : null,
    },
    draft,
  )
  vi.spyOn(measurementClient, 'capture').mockImplementation(async (request) => doneFor(request))
  vi.spyOn(roomApiRoom, 'roomAnalyzeCaptures').mockImplementation(async (input) => ({
    ...(await analyze(input)),
    magnitude: off(room.target, measuredAfterDb),
  }))
  const previous =
    previousDb === undefined
      ? null
      : { average: off(room.target, previousDb), left: null, right: null }
  return (await verifyPosition(draft, design, undefined, previous)).verification
}

/**
 * What `measurePreviousFilter` turned on, in order, and the sweeps it played.
 * `used` is the correction of `output`; the speakers play.
 */
async function previousFilter(used: string | null, refinedId?: string, output = 'speakers') {
  const activated: string[] = []
  const sweeps: string[] = []
  vi.spyOn(soundsApi, 'outputSounds').mockResolvedValue({
    playing: 'speakers',
    sounds: { [output]: { ...newSound(), correction: used } },
  })
  vi.spyOn(api, 'profileActivate').mockImplementation(async (id, on) => {
    activated.push(on ? `${id} on ${on}` : id)
    return {} as never
  })
  vi.spyOn(measurementClient, 'capture').mockImplementation(async (request) => {
    sweeps.push(`${request.capture?.pointId} ${request.capture?.channel}`)
    expect(request.keepLiveProcessing).toBe(true)
    return doneFor(request)
  })
  const draft = createDraft()
  if (output !== 'speakers') draft.setup.outputUid = output
  const seat = await measurePreviousFilter(draft, refinedId)
  return { seat, activated, sweeps }
}

afterEach(() => vi.restoreAllMocks())

describe('the seat check', () => {
  it('compares the seat with itself, not with the average of every spot', async () => {
    const result = await check(4, createDraft().points[0].id)
    expect(result.rmsBeforeDb).toBeCloseTo(5)
    expect(result.rmsAfterDb).toBeCloseTo(4)
    expect(result.outcome).toBe('marginal')
    expect(result.curves!.before[0].db - result.curves!.target[0].db).toBeCloseTo(5)
  })

  it('compares with the previous filter at that seat when it was measured', async () => {
    const result = await check(4, createDraft().points[0].id, 2)
    expect(result.comparedWith).toBe('previous')
    expect(result.rmsBeforeDb).toBeCloseTo(2)
    expect(result.outcome).toBe('fail')
    expect(result.curves!.before[0].db - result.curves!.target[0].db).toBeCloseTo(2)
    expect((await check(4, createDraft().points[0].id)).comparedWith).toBe('uncorrected')
  })

  it('uses the average when the room keeps no curve of the seat', async () => {
    expect((await check(4)).rmsBeforeDb).toBe(3)
    expect((await check(4, 'another-spot')).rmsBeforeDb).toBe(3)
  })
})

describe('a Stop between the two sweeps of the seat', () => {
  it('plays no second sweep and gives the first one back', async () => {
    const draft = createDraft()
    const release = vi.spyOn(api, 'call')
    const capture = vi.spyOn(measurementClient, 'capture').mockImplementation(async (request) => {
      await cancelSurveyCapture(draft)
      return doneFor(request)
    })
    const design = adaptDesign(await roomRedesign('room-test', target), draft)
    await expect(verifyPosition(draft, design)).rejects.toMatchObject({
      code: 'measure.cancelled',
    })
    expect(capture).toHaveBeenCalledTimes(1)
    expect(release).toHaveBeenCalledWith('capture_release_handles', {
      surveyId: draft.id,
      handles: [`${draft.id}/p0-verify/left`],
    })
  })
})

describe('a room measured on other channels than the sound uses', () => {
  it('is not judged by the wrong speakers', async () => {
    const outputs = await outputsApi.getOutputsState()
    const capture = vi
      .spyOn(measurementClient, 'capture')
      .mockImplementation(async (request) => doneFor(request))
    const draft = createDraft()
    draft.setup = { ...draft.setup, outputUid: outputs.activeOutputId!, outputPair: 2 }
    const design = adaptDesign(await roomRedesign('room-test', target), draft)
    await expect(verifyPosition(draft, design)).rejects.toMatchObject({
      code: 'room.verify.other_channels',
      message: expect.stringContaining('measured on channels 3 and 4'),
    })
    expect(capture).not.toHaveBeenCalled()
    draft.setup.outputPair = 0
    expect((await verifyPosition(draft, design)).verification).toBeDefined()
    expect(capture).toHaveBeenCalledTimes(2)
  })

  it('is saved, and Apply says why the sound could not move there', async () => {
    const draft = createDraft()
    draft.setup = { ...draft.setup, outputUid: 'out-main', outputPair: 10 }
    const engine = createSurveyEngine({ persist: false, initialDraft: draft })
    await engine.verify()
    expect(engine.getState().error).toBe(
      'Sound plays on channels 1 and 2, but this room was measured on channels 11 and 12. Those channels are not on this device. The room is saved.',
    )
  })
})

describe('the previous filter', () => {
  it('is measured at the seat through live audio, as it is', async () => {
    const { seat, activated, sweeps } = await previousFilter('headphones')
    expect(seat?.average.length).toBeGreaterThan(0)
    expect(sweeps).toEqual(['p0-previous left', 'p0-previous right'])
    expect(activated).toEqual([])
  })

  it('is the refined room, which plays for its sweep only', async () => {
    const { activated, sweeps } = await previousFilter('headphones', 'room-den')
    expect(sweeps).toHaveLength(2)
    expect(activated).toEqual(['room-den', 'headphones'])
  })

  it('belongs to the measured output, not to the one that plays', async () => {
    const { activated } = await previousFilter('headphones', 'room-den', 'monitors')
    expect(activated).toEqual(['room-den on monitors', 'headphones on monitors'])
  })

  it('leaves the output without a correction when it had none', async () => {
    const { activated } = await previousFilter(null, 'room-den')
    expect(activated).toEqual(['room-den', 'flat'])
  })

  it('is not there when the output has no correction', async () => {
    expect(await previousFilter(null)).toEqual({ seat: null, activated: [], sweeps: [] })
  })
})
