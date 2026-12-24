import { describe, expect, it } from 'vitest'
import {
  roomAnalyzeCaptures,
  roomApplyTarget,
  roomRedesign,
  roomTargetCatalog,
  roomTargetCurve,
  type RoomTargetSpec,
  weakestBandSnr,
  mergeSpotChannels,
  adaptAnalysis,
} from './roomApi'
import { outputChannelFor } from './measuredChannels'
import type { MeasureTake } from './measureApi'
import { onTracking, trackingHold, trackingStart, trackingStop } from './trackingApi'
import { createDraft } from '@/lib/survey'
import { mockInvoke } from './mock'

describe('phone level check mock', () => {
  it('needs the desktop app', async () => {
    await expect(
      mockInvoke('room_phone_level_check', {
        request: { outputUid: 'test-output', levelDbfs: -20, sampleRate: 48_000 },
      }),
    ).rejects.toMatchObject({ code: 'room.phone_level.desktop' })
  })
})

function handles(count: number): string[] {
  return Array.from({ length: count }, (_, index) => `survey-a/p${index}/left`)
}

const defaultTarget: RoomTargetSpec = {
  preset: 'livingRoomWarm',
  adaptiveSlopeDbPerOct: -0.7,
  fineTune: { bassDb: 0, trebleDb: 0 },
  nightAmount: 0,
  dialogue: false,
}

describe('mergeSpotChannels', () => {
  it('averages left and right at each spot and keeps one-sided spots', () => {
    const curve = (db: number) => [{ hz: 100, db }]
    expect(
      mergeSpotChannels(
        [
          { pointId: 'p0', magnitude: curve(-2) },
          { pointId: 'p1', magnitude: curve(1) },
        ],
        [{ pointId: 'p0', magnitude: curve(4) }],
      ),
    ).toEqual([
      { pointId: 'p0', magnitude: curve(1) },
      { pointId: 'p1', magnitude: curve(1) },
    ])
    expect(mergeSpotChannels(undefined, undefined)).toEqual([])
  })
})

describe('room target browser mocks', () => {
  it('lists a catalog with exactly one default card', async () => {
    const catalog = await roomTargetCatalog()
    expect(catalog.length).toBeGreaterThan(0)
    expect(catalog.filter((entry) => entry.default).map((entry) => entry.id)).toEqual([
      'livingRoomWarm',
    ])
  })

  it('draws the target as 96 points with 0 dB near 1 kHz', async () => {
    const curve = await roomTargetCurve(defaultTarget)
    expect(curve).toHaveLength(96)
    expect(curve[0].hz).toBeCloseTo(20, 6)
    expect(curve[95].hz).toBeCloseTo(20_000, 3)
    expect(curve.every((point) => Number.isFinite(point.hz) && Number.isFinite(point.db))).toBe(
      true,
    )
    const near1k = curve.reduce((best, point) =>
      Math.abs(point.hz - 1000) < Math.abs(best.hz - 1000) ? point : best,
    )
    expect(Math.abs(near1k.db)).toBeLessThan(0.3)
  })
})

describe('mock analysis convergence', () => {
  it('tracks the capture count and settles once the change is below 0.3 dB', async () => {
    const five = await roomAnalyzeCaptures({
      surveyId: 'survey-a',
      handles: handles(5),
      micText: null,
    })
    expect(five.convergence?.spots).toBe(5)
    // 1.5 / 5 = 0.3 exactly, so the first settled capture count is 6.
    expect(five.convergence?.changeDb).toBeCloseTo(0.3, 12)

    const six = await roomAnalyzeCaptures({
      surveyId: 'survey-a',
      handles: handles(6),
      micText: null,
    })
    expect(six.convergence?.settled).toBe(true)
    expect(six.convergence?.changeDb).toBeLessThan(0.3)
  })

  it('reports no change below two captures and hits the cap at fifteen', async () => {
    const one = await roomAnalyzeCaptures({
      surveyId: 'survey-a',
      handles: handles(1),
      micText: null,
    })
    expect(one.convergence?.changeDb).toBeNull()
    expect(one.convergence?.settled).toBe(false)

    const fifteen = await roomAnalyzeCaptures({
      surveyId: 'survey-a',
      handles: handles(15),
      micText: null,
    })
    expect(fifteen.convergence?.atCap).toBe(true)
  })
})

describe('target redesign browser mocks', () => {
  it('previews a design and applies it without a desktop shell', async () => {
    const design = await roomRedesign('room-living-room', defaultTarget)
    expect(design.roomTarget).toEqual(defaultTarget)
    expect(design.target).toHaveLength(design.measured.length)
    expect(design.target.every((point) => Number.isFinite(point.db))).toBe(true)

    const profile = await roomApplyTarget('room-living-room', defaultTarget)
    expect(profile.id).toBe('room-living-room')
    expect(profile.correction.mode).toBe('room')
    if (profile.correction.mode === 'room') {
      expect(profile.correction.target).toEqual(defaultTarget)
    }
  })
})

describe('tracking browser mocks', () => {
  it('resolve without effect and subscribe with a no-op unsubscribe', async () => {
    const output = { outputUid: 'test-output', outputPair: 0, levelDbfs: -20 }
    await expect(trackingStart(output, false, null, 1.0, 1.1)).resolves.toBeUndefined()
    await expect(trackingHold(0)).resolves.toBeUndefined()
    await expect(trackingHold(1)).resolves.toBeUndefined()
    await expect(trackingStop()).resolves.toBeUndefined()

    let notices = 0
    const unsubscribe = await onTracking(() => {
      notices += 1
    })
    unsubscribe()
    expect(notices).toBe(0)
  })
})

describe('weakestBandSnr', () => {
  const take = (lowDb: number | null) =>
    ({
      bandSnr:
        lowDb === null
          ? null
          : { lowDb, midDb: 30, highDb: 30, passes: lowDb >= 20, bassFails: lowDb < 20 },
    }) as MeasureTake

  it('keeps the take with the weakest bass so a noisy spot is measured again', () => {
    expect(weakestBandSnr([take(26), take(17), take(null)])?.lowDb).toBe(17)
    expect(weakestBandSnr([take(null)])).toBeNull()
    expect(weakestBandSnr([])).toBeNull()
  })
})

describe('outputChannelFor', () => {
  it('follows the channel swap for single speakers only', () => {
    expect(outputChannelFor('left', 2)).toBe(2)
    expect(outputChannelFor('right', 2)).toBe(3)
    expect(outputChannelFor('left', 2, true)).toBe(3)
    expect(outputChannelFor('right', 2, true)).toBe(2)
    expect(outputChannelFor('both', 2, true)).toBe(2)
  })
})

describe('spatial average', () => {
  it('ignores where the spots are', async () => {
    const room = await roomAnalyzeCaptures({
      surveyId: 'survey-r1',
      handles: ['a', 'b', 'c', 'd', 'e'],
      micText: null,
    })
    const draft = createDraft()
    const moved = {
      ...draft,
      points: draft.points
        .map((point, index) => ({ ...point, x: point.x + index * 0.37, y: 5 - point.y }))
        .reverse(),
    }
    const before = adaptAnalysis(room, draft)
    const after = adaptAnalysis(room, moved)
    expect(after.average).toStrictEqual(before.average)
    expect(after.measuredLeft).toStrictEqual(before.measuredLeft)
    expect(after.measuredRight).toStrictEqual(before.measuredRight)
  })
})
