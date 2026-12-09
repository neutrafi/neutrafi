import { describe, expect, it, vi } from 'vitest'
import {
  RING_RADIUS_M,
  autoCaptureDecision,
  captureProblem,
  liveFrame,
  nextTrigger,
  ringCentres,
  sweepMove,
  type AutoCaptureInput,
} from './autoCapture'
import {
  buildAnalysis,
  createDraft,
  createMockSurveyEngine,
  type CaptureSummary,
  type SurveyCapture,
  type SurveyChannel,
  type SurveyDraft,
  type SurveyPoint,
  type SurveyProviders,
} from '@/lib/survey'

const ring = { x: 3, y: 2.76, radiusM: RING_RADIUS_M }
const at = (x: number, y: number, still: boolean, tracking: 'ok' | 'searching' | 'lost' = 'ok') =>
  ({ running: true, dot: { x, y, tracking }, still }) satisfies AutoCaptureInput['tracking']

describe('autoCaptureDecision', () => {
  it('captures only when the dot holds still inside the next ring', () => {
    expect(
      autoCaptureDecision({ tracking: at(3.03, 2.8, true), nextRing: ring, busy: false }),
    ).toBe('capture')
    expect(
      autoCaptureDecision({ tracking: at(3.03, 2.8, false), nextRing: ring, busy: false }),
    ).toBe('holdStill')
    expect(
      autoCaptureDecision({ tracking: at(3.2, 2.76, true), nextRing: ring, busy: false }),
    ).toBe('idle')
  })

  it('stays idle while busy, without locating, or when the track is lost', () => {
    expect(autoCaptureDecision({ tracking: at(3, 2.76, true), nextRing: ring, busy: true })).toBe(
      'idle',
    )
    expect(autoCaptureDecision({ tracking: null, nextRing: ring, busy: false })).toBe('idle')
    expect(
      autoCaptureDecision({ tracking: at(3, 2.76, true, 'lost'), nextRing: ring, busy: false }),
    ).toBe('idle')
    expect(
      autoCaptureDecision({
        tracking: at(3, 2.76, true, 'searching'),
        nextRing: ring,
        busy: false,
      }),
    ).toBe('idle')
    expect(autoCaptureDecision({ tracking: at(3, 2.76, true), nextRing: null, busy: false })).toBe(
      'idle',
    )
  })
})

describe('the seat ring', () => {
  it('gates nothing for the seat: still anywhere captures', () => {
    const anywhere = { x: 0, y: 0, radiusM: Infinity }
    expect(autoCaptureDecision({ tracking: at(4, 1, true), nextRing: anywhere, busy: false })).toBe(
      'capture',
    )
  })

  it('places every other ring at the seat anchor plus its layout offset, unscaled', () => {
    const points = createDraft().points
    expect(ringCentres(points, null)).toBeNull()
    const centres = ringCentres(points, { xM: 1.1, yM: 1.9 })!
    expect(centres[0].id).toBe('p0')
    expect(centres[0].xM).toBeCloseTo(1.1)
    expect(centres[0].yM).toBeCloseTo(1.9)
    // "40 cm left" and "30 cm forward" of the seat.
    expect(centres[1].xM).toBeCloseTo(0.7)
    expect(centres[1].yM).toBeCloseTo(1.9)
    expect(centres[3].xM).toBeCloseTo(1.1)
    expect(centres[3].yM).toBeCloseTo(1.6)
  })
})

describe('nextTrigger', () => {
  it('fires once per spot and re-arms only after the dot leaves or moves', () => {
    let fired: string | null = null
    const step = (decision: 'idle' | 'holdStill' | 'capture', id: string, busy = false) => {
      const result = nextTrigger(fired, decision, id, busy)
      fired = result.fired
      return result.fire
    }
    expect(step('capture', 'p0')).toBe(true)
    expect(step('capture', 'p0')).toBe(false)
    // The sweep runs: busy keeps the guard.
    expect(step('idle', 'p0', true)).toBe(false)
    expect(step('capture', 'p0')).toBe(false)
    // The mic moved: one more capture is allowed.
    expect(step('holdStill', 'p0')).toBe(false)
    expect(step('capture', 'p0')).toBe(true)
    // The next spot is a new trigger.
    expect(step('capture', 'p1')).toBe(true)
  })
})

describe('captureProblem', () => {
  const clean: CaptureSummary = { pointId: 'p0', accepted: true, message: 'ok' }
  it('rejects a moved, clipped or noisy take and keeps a clean one', () => {
    expect(captureProblem(clean, null)).toBeNull()
    expect(captureProblem(clean, 0.015)).toBeNull()
    expect(captureProblem(clean, 0.03)).toBe('moved')
    expect(captureProblem({ ...clean, clipped: true }, null)).toBe('clipped')
    expect(captureProblem({ ...clean, tooQuiet: true }, null)).toBe('noisy')
    expect(
      captureProblem(
        {
          ...clean,
          bandSnr: { lowDb: 18, midDb: 30, highDb: 30, passes: false, bassFails: true },
        },
        null,
      ),
    ).toBe('noisy')
    expect(
      captureProblem(
        { pointId: 'p0', accepted: false, message: '', code: 'measure.clipped' },
        null,
      ),
    ).toBe('clipped')
    expect(
      captureProblem({ pointId: 'p0', accepted: false, message: '', cancelled: true }, 0.5),
    ).toBeNull()
  })

  it('reads a move only once a new report arrives', () => {
    expect(sweepMove(null, null)).toBeNull()
    expect(sweepMove(0.01, 0.01)).toBeNull()
    expect(sweepMove(0.01, 0.04)).toBe(0.04)
  })
})

describe('liveFrame', () => {
  const speakers = { left: { x: 1.7, y: 0.5 }, right: { x: 4.3, y: 0.5 } }
  it('scales the grille onto the map speakers, then pins to the seat', () => {
    const scaled = liveFrame(2, speakers, null)
    expect(scaled.scale).toBeCloseTo(1.3)
    expect(scaled.toMap({ x: 2, y: 0 })).toEqual({ x: 4.3, y: 0.5 })
    const pinned = liveFrame(2, speakers, { live: { x: 1, y: 1.8 }, map: { x: 3, y: 2.76 } })
    const moved = pinned.toMap({ x: 1.4, y: 1.8 })
    expect(moved.x).toBeCloseTo(3.4)
    expect(moved.y).toBeCloseTo(2.76)
  })
})

function captureFor(point: SurveyPoint, channel: SurveyChannel): SurveyCapture {
  return {
    handle: `survey-test/${point.id}/${channel}`,
    pointId: point.id,
    label: point.note ?? `Point ${point.label}`,
    channel,
    sampleRate: 48_000,
    preview: [],
    peakDb: -8,
    levelDb: -18,
    directDelayMs: 3.2,
    snrDb: 44,
    rt60S: 0.32,
    driftPpm: null,
    driftWarning: null,
    clipped: false,
  }
}

function liveEngine(draft?: SurveyDraft) {
  const analyze = vi.fn<NonNullable<SurveyProviders['analyze']>>(async (current) => ({
    analysis: buildAnalysis(current),
  }))
  const capture = vi.fn<NonNullable<SurveyProviders['capture']>>(
    async (_draft, point, channel) => ({
      capture: captureFor(point, channel),
      summary: { pointId: point.id, channel, accepted: true, message: 'ok' },
    }),
  )
  const engine = createMockSurveyEngine({
    persist: false,
    initialDraft: draft,
    providers: { analyze, capture },
  })
  if (draft) engine.resumeSurvey()
  else engine.startSurvey()
  return { engine, analyze, capture }
}

describe('positions never feed the analysis (positioning rule R1, R2)', () => {
  it('passes the same captures whether or not tracking positions picked the moment', async () => {
    const tapped = liveEngine()
    await tapped.engine.capturePoint()
    await tapped.engine.capturePoint()

    // The same survey with moved spot positions, captured by the auto trigger.
    const moved = createDraft()
    moved.points = moved.points.map((point) => ({ ...point, x: point.x + 0.37, y: point.y - 0.2 }))
    const auto = liveEngine(moved)
    expect(auto.engine.getState().draft.points[0].x).toBeCloseTo(3.37)
    for (let spot = 0; spot < 2; spot += 1) {
      const next = auto.engine.getState().draft.points.find((point) => !point.captured)!
      const decision = autoCaptureDecision({
        tracking: at(next.x, next.y, true),
        nextRing: { x: next.x, y: next.y, radiusM: RING_RADIUS_M },
        busy: false,
      })
      expect(decision).toBe('capture')
      await auto.engine.capturePoint()
    }

    await vi.waitFor(() => expect(tapped.analyze).toHaveBeenCalled())
    await vi.waitFor(() => expect(auto.analyze).toHaveBeenCalled())
    const inputs = (call: Parameters<NonNullable<SurveyProviders['analyze']>>) => call[1]
    expect(inputs(auto.analyze.mock.lastCall!)).toEqual(inputs(tapped.analyze.mock.lastCall!))
    for (const capture of inputs(auto.analyze.mock.lastCall!)) {
      expect(Object.keys(capture)).not.toEqual(expect.arrayContaining(['x', 'y']))
    }
  })
})

describe('rejected captures', () => {
  it('retries once at once, then waits, and never analyses the rejected takes', async () => {
    const { engine, analyze, capture } = liveEngine()
    await engine.capturePoint()
    await engine.capturePoint()
    const spot = engine.getState().draft.points[1]
    expect(spot.captured).toBe(true)
    capture.mockClear()

    await engine.rejectCapture(spot.id, 'moved')
    // Left and right measured again.
    expect(capture).toHaveBeenCalledTimes(2)
    expect(engine.getState().retry).toMatchObject({ pointId: spot.id, attempts: 1 })

    capture.mockClear()
    await engine.rejectCapture(spot.id, 'moved')
    expect(capture).not.toHaveBeenCalled()
    expect(engine.getState().retry).toMatchObject({ pointId: spot.id, attempts: 2 })
    expect(engine.getState().draft.points[1].captured).toBe(false)

    engine.skipPoint(spot.id)
    expect(engine.getState().draft.points[1].skipped).toBe(true)
    await engine.capturePoint()
    await vi.waitFor(() =>
      expect(analyze.mock.lastCall?.[1].map((item) => item.pointId)).toEqual([
        'p0',
        'p0',
        'p2',
        'p2',
      ]),
    )
  })
})
