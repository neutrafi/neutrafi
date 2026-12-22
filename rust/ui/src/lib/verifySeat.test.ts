import { afterEach, describe, expect, it, vi } from 'vitest'
import { createDraft } from '@/lib/survey'
import { doneFor } from '@/test/measureDone'
import type { ResponsePoint } from '@/types'
import { measurementClient } from './measureApi'
import { adaptDesign } from './roomApiAdapt'
import { roomRedesign, verifyPosition } from './roomApi'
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
async function check(measuredAfterDb: number, seatId?: string) {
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
  return (await verifyPosition(draft, design)).verification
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

  it('uses the average when the room keeps no curve of the seat', async () => {
    expect((await check(4)).rmsBeforeDb).toBe(3)
    expect((await check(4, 'another-spot')).rmsBeforeDb).toBe(3)
  })
})
