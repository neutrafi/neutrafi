import { describe, expect, it, vi } from 'vitest'
import {
  STEP_INDEX,
  createDraft,
  createInitialState,
  type SurveyEngine,
  type SurveyState,
} from '@/lib/survey'
import { LEVEL_READINGS } from '@/lib/mock'
import { makePoints } from '@/lib/survey/draft'
import type { RoomCurveInfo } from '@/lib/roomApi'
import type { SavedRoomTarget } from '@/lib/roomTargets'
import type { RemoteActionNotice } from '@/lib/remoteViewApi'
import { NOT_LOCATING, phoneMapFromPair, runRemoteAction, surveyRemoteView } from './remoteView'

function stateAt(step: number, patch: Partial<SurveyState> = {}): SurveyState {
  return { ...createInitialState(createDraft()), status: 'active', stepIndex: step, ...patch }
}

/** The state with the first `count` spots captured. */
function withCaptured(state: SurveyState, count: number): SurveyState {
  return {
    ...state,
    draft: {
      ...state.draft,
      points: state.draft.points.map((point, index) => ({ ...point, captured: index < count })),
    },
  }
}

function fakeEngine() {
  return {
    next: vi.fn(),
    setArea: vi.fn(),
    capturePoint: vi.fn(),
    skipPoint: vi.fn(),
    finishEarly: vi.fn(),
    togglePoint: vi.fn(),
    setRoomTarget: vi.fn(),
    setCorrection: vi.fn(),
    checkLevel: vi.fn(),
    setLevelState: vi.fn(),
    retryPoint: vi.fn(),
  }
}

function act(state: SurveyState, action: string, value?: unknown, saved: SavedRoomTarget[] = []) {
  const engine = fakeEngine()
  const notice = { surveyId: 's', action, value } as RemoteActionNotice
  const taken = runRemoteAction(notice, state, engine as unknown as SurveyEngine, null, saved)
  return { taken, engine }
}

const card = (id: string, name: string, group: RoomCurveInfo['group'], pro = false) =>
  ({ id, name, group, description: `${name} card`, pro }) as RoomCurveInfo

describe('phoneMapFromPair', () => {
  it('places pair-frame points like the desktop places the dot', () => {
    // Speakers 2 m apart: the left speaker is the map's left speaker, and one
    // spacing in front of the middle is the map's seat.
    expect(phoneMapFromPair(0, 0, 2, 2)).toEqual({ xM: 1.1, yM: 0.7 })
    expect(phoneMapFromPair(1, 2, 2, 2)).toEqual({ xM: 3, yM: 2.9 })
    // The same numbers as in the desktop's test `phone_positions_follow_the_map_speakers`.
    expect(phoneMapFromPair(0.9, 3, 1.8, 3)).toEqual({ xM: 3, yM: 2.9 })
    expect(phoneMapFromPair(-9, 9, 1.8, 3)).toEqual({ xM: 0, yM: 4 })
  })
})

describe('surveyRemoteView', () => {
  it('lists the setup to confirm', () => {
    const view = surveyRemoteView(stateAt(STEP_INDEX.setup), null, null)
    expect(view?.view).toBe('setup_confirm')
    expect(view?.actions).toEqual(['confirm_setup'])
    expect(view?.data.rows).toContainEqual({ label: 'Channels', value: 'Left and right' })
  })

  it('locks the area once a spot is measured', () => {
    expect(surveyRemoteView(stateAt(STEP_INDEX.area), null, null)?.actions).toContain('choose_area')
    const measured = withCaptured(stateAt(STEP_INDEX.area), 1)
    expect(surveyRemoteView(measured, null, null)?.actions).toEqual(['continue'])
  })

  it('shows the levels as not checked before a reading', () => {
    const view = surveyRemoteView(stateAt(STEP_INDEX.levels), null, null)
    expect(view?.view).toBe('levels')
    expect(view?.data.prompt).toBe('Not checked yet')
    expect(view?.data.meter).toBeUndefined()
  })

  it('asks for the same thing as the computer after a level test', () => {
    const levels = (patch: Partial<SurveyState>) =>
      surveyRemoteView(stateAt(STEP_INDEX.levels, patch), null, null)?.data
    expect(levels({ level: LEVEL_READINGS['too-quiet'] })).toMatchObject({
      prompt: 'Turn the speakers up a little',
      body: 'The test was too quiet to measure the bass.',
    })
    const playing = stateAt(STEP_INDEX.levels, { level: LEVEL_READINGS.good, busy: 'level' })
    expect(surveyRemoteView(playing, null, null)).toMatchObject({
      actions: [],
      data: { prompt: 'Playing a test sound…' },
    })
    expect(levels({ error: 'The phone stopped sending sound.' })).toMatchObject({
      prompt: 'The test could not run',
      body: 'The phone stopped sending sound.',
    })
  })

  it('offers tap capture without live locating and Stop here after the minimum', () => {
    const early = surveyRemoteView(withCaptured(stateAt(STEP_INDEX.measure), 2), null, null)
    expect(early?.actions).toEqual(['start_capture', 'skip'])
    expect(early?.data.body).toBe(NOT_LOCATING)
    expect(early?.data.spots).toEqual({ captured: 2, min: 5, max: 15 })
    const rings = early?.data.rings as Array<{ state: string }>
    expect(rings.filter((ring) => ring.state === 'done')).toHaveLength(2)
    expect(rings.filter((ring) => ring.state === 'next')).toHaveLength(1)

    const enough = surveyRemoteView(withCaptured(stateAt(STEP_INDEX.measure), 5), null, null)
    expect(enough?.actions).toContain('stop_here')
  })

  it('says how the speakers step went', () => {
    const body = (tracking: object) =>
      surveyRemoteView(
        stateAt(STEP_INDEX.speakers),
        { running: true, held: [true, false], grille: null, ...tracking } as unknown as Parameters<
          typeof surveyRemoteView
        >[1],
        null,
      )?.data
    expect(body({})?.body).toBe('Now hold the phone 2–3 cm from the right speaker.')
    const failed = body({ grilleFailed: true })
    expect(failed?.body).toMatch(/^Only one speaker was found\./)
    expect(failed?.speakers).toEqual([
      { side: 'left', state: 'found' },
      { side: 'right', state: 'failed' },
    ])
    expect(body({ held: [true, true], grille: { spacingM: 2, swapped: true } })?.body).toMatch(
      /^Left and right are swapped\./,
    )
  })

  it('rings follow the measured seat once locating has found the speakers', () => {
    const base = withCaptured(stateAt(STEP_INDEX.measure, { seatAnchor: { xM: 1, yM: 2 } }), 1)
    const tracking = {
      running: true,
      grille: { spacingM: 2, swapped: false },
      position: null,
    } as unknown as Parameters<typeof surveyRemoteView>[1]
    const rings = surveyRemoteView(base, tracking, null)?.data.rings as Array<{
      xM: number
      yM: number
    }>
    // The seat ring sits on the anchor, the next one 40 cm to its left. The fourth is
    // 30 cm in front: 2.2 map metres per 2 m in depth.
    expect(rings[0]).toMatchObject({ xM: 3, yM: 2.9 })
    expect(rings[1].xM).toBeCloseTo(3 - 0.4 * 1.9)
    expect(rings[3].yM).toBeCloseTo(2.9 - 0.3 * 1.1)
  })

  it('keeps the rings on the phone map when the seat is far from the speakers', () => {
    const ringsFor = (area: 'seat' | 'sofa', spacingM: number, seatM: number | null) => {
      const state = stateAt(STEP_INDEX.measure, {
        seatAnchor: seatM === null ? null : { xM: spacingM / 2, yM: seatM },
      })
      const draft = { ...state.draft, area, points: makePoints(area) }
      const tracking = {
        running: true,
        grille: { spacingM, swapped: false },
        position: null,
      } as unknown as Parameters<typeof surveyRemoteView>[1]
      const data = surveyRemoteView({ ...state, draft }, tracking, null)?.data
      return {
        rings: data?.rings as Array<{ xM: number; yM: number }>,
        mapDepthM: data?.mapDepthM,
      }
    }
    // Speakers 1.8 m apart, the seat 3 m away: the seat is the map's seat.
    const far = ringsFor('seat', 1.8, 3)
    expect(far.mapDepthM).toBe(3)
    expect(far.rings[0]).toMatchObject({ xM: 3, yM: 2.9 })
    expect(far.rings[4].yM).toBeCloseTo(0.7 + (3.3 * 2.2) / 3)
    for (const area of ['seat', 'sofa'] as const) {
      for (const spacingM of [1.2, 1.8, 2.7, 4]) {
        for (const seatM of [null, 0.7, 1.5, 3, 6]) {
          for (const { xM, yM } of ringsFor(area, spacingM, seatM).rings) {
            expect(Math.abs(xM - 3)).toBeLessThanOrEqual(3)
            expect(Math.abs(yM - 2)).toBeLessThanOrEqual(2)
          }
        }
      }
    }
  })

  it('asks to hold still while a spot is measured', () => {
    const view = surveyRemoteView(stateAt(STEP_INDEX.measure, { busy: 'capture' }), null, null)
    expect(view?.data.status).toBe('Hold still…')
    expect(view?.actions).toEqual([])
  })

  it('offers Retry and Skip after one automatic retry on a spot', () => {
    const state = withCaptured(stateAt(STEP_INDEX.measure), 1)
    const next = state.draft.points[1]
    const retry = {
      ...state,
      retry: { pointId: next.id, label: next.label, reason: 'moved' as const, attempts: 2 },
    }
    const view = surveyRemoteView(retry, null, null)
    expect(view?.actions).toEqual(['retry', 'skip'])
    expect(view?.data.status).toBe(`Spot ${next.label} did not measure cleanly`)
    expect(view?.data.body).toBe('You moved again. Try once more, or skip this spot.')
    // The seat holds the map in place, so it can only be measured again.
    const seat = { ...retry, draft: stateAt(STEP_INDEX.measure).draft }
    seat.retry = { pointId: seat.draft.points[0].id, label: '1', reason: 'moved', attempts: 2 }
    const seatView = surveyRemoteView(seat, null, null)
    expect(seatView?.actions).toEqual(['retry'])
    expect(seatView?.data.body).toBe('You moved again. Try once more.')
    const engine = fakeEngine()
    expect(
      runRemoteAction(
        { surveyId: 's', action: 'retry' } as RemoteActionNotice,
        retry,
        engine as unknown as SurveyEngine,
        null,
      ),
    ).toBe(true)
    expect(engine.retryPoint).toHaveBeenCalledWith(next.id)
  })

  it('shows a paused measure as an error view', () => {
    const view = surveyRemoteView(
      stateAt(STEP_INDEX.measure, { error: 'Audient iD14 disconnected.' }),
      null,
      null,
    )
    expect(view).toMatchObject({ view: 'error', actions: [] })
    expect(view?.data.title).toBe('Measuring paused')
  })

  it('says why measuring waits after a device was replaced', () => {
    const base = stateAt(STEP_INDEX.measure)
    const state = { ...base, draft: { ...base.draft, levelMic: 'the-mic-before' } }
    expect(surveyRemoteView(state, null, null)).toMatchObject({
      view: 'error',
      actions: [],
      data: {
        body: 'Check the level of the new microphone first. Go on in Neutrafi on your computer.',
      },
    })
  })

  it('draws the target cards from the catalog without Pro or add-on cards', () => {
    const catalog = [
      card('livingRoomWarm', 'Living-room warm', 'research'),
      card('naturalSlope', 'Natural slope', 'research'),
      card('studioReference', 'Studio reference', 'standards', true),
      card('night', 'Night', 'addOn'),
    ]
    const view = surveyRemoteView(stateAt(STEP_INDEX.target), null, catalog)
    expect(view?.data.cards).toEqual([
      {
        id: 'livingRoomWarm',
        name: 'Living-room warm',
        description: 'Living-room warm card',
        selected: true,
      },
      {
        id: 'naturalSlope',
        name: 'Natural slope',
        description: 'Natural slope card',
        selected: false,
      },
    ])
    expect(view?.data.addons).toEqual({ night: false, dialogue: false })
  })

  it('lists the saved targets and marks the one in use', () => {
    const state = stateAt(STEP_INDEX.target)
    const saved: SavedRoomTarget[] = [
      { name: 'Movie night', target: { ...state.draft.roomTarget, dialogue: true } },
      { name: 'Late evening', target: state.draft.roomTarget },
    ]
    expect(surveyRemoteView(state, null, null, saved)?.data.saved).toEqual([
      { id: 'saved:0', name: 'Movie night', selected: false },
      { id: 'saved:1', name: 'Late evening', selected: true },
    ])
  })

  it('shows an active custom curve as the chosen card', () => {
    const base = stateAt(STEP_INDEX.target)
    const state = {
      ...base,
      draft: {
        ...base.draft,
        roomTarget: {
          ...base.draft.roomTarget,
          custom: { points: [{ hz: 100, db: 1 }] },
        },
      },
    } as SurveyState
    const cards = surveyRemoteView(state, null, null)?.data.cards as Array<{
      id: string
      selected: boolean
    }>
    expect(cards.map((card) => [card.id, card.selected])).toEqual([
      ['custom', true],
      ['livingRoomWarm', false],
    ])
  })

  it('notes the bass-only range for a phone without a calibration file', () => {
    const base = stateAt(STEP_INDEX.strength)
    const phone = {
      ...base,
      draft: { ...base.draft, setup: { ...base.draft.setup, micSource: 'phone' as const } },
    }
    expect(surveyRemoteView(phone, null, null)?.data.rangeNote).toBe(
      'Corrects 20 Hz–350 Hz: the bass, where a phone mic is reliable.',
    )
    expect(surveyRemoteView(base, null, null)?.data.rangeNote).toBeUndefined()
  })

  it('leaves Listen and Apply to their steps', () => {
    expect(surveyRemoteView(stateAt(STEP_INDEX.listen), null, null)).toBeNull()
    expect(surveyRemoteView(stateAt(STEP_INDEX.apply), null, null)).toBeNull()
  })
})

describe('runRemoteAction', () => {
  it('chooses the area only before any capture', () => {
    expect(
      act(stateAt(STEP_INDEX.area), 'choose_area', { area: 'sofa' }).engine.setArea,
    ).toHaveBeenCalledWith('sofa')
    const measured = withCaptured(stateAt(STEP_INDEX.area), 1)
    expect(act(measured, 'choose_area', { area: 'sofa' }).taken).toBe(false)
    expect(act(stateAt(STEP_INDEX.area), 'choose_area', { area: 'kitchen' }).taken).toBe(false)
  })

  it('removes an active spot and never restores one', () => {
    const state = withCaptured(stateAt(STEP_INDEX.results), 5)
    const id = state.draft.points[1].id
    expect(act(state, 'remove_spot', { pointId: id }).engine.togglePoint).toHaveBeenCalledWith(id)
    const removed = {
      ...state,
      draft: {
        ...state.draft,
        points: state.draft.points.map((point) =>
          point.id === id ? { ...point, active: false } : point,
        ),
      },
    }
    expect(act(removed, 'remove_spot', { pointId: id }).taken).toBe(false)
    // A tap that arrives after Continue would drop the average the target needs.
    const gone = { ...state, stepIndex: STEP_INDEX.target }
    expect(act(gone, 'remove_spot', { pointId: id }).taken).toBe(false)
  })

  it('neither starts nor skips a spot while one is measured', () => {
    const measuring = stateAt(STEP_INDEX.measure)
    expect(act(measuring, 'start_capture').taken).toBe(true)
    expect(act(measuring, 'skip').taken).toBe(true)
    const busy = { ...measuring, busy: 'capture' as const }
    expect(act(busy, 'start_capture').taken).toBe(false)
    expect(act(busy, 'skip').taken).toBe(false)
  })

  it('clamps fine-tune and validates target ids and add-ons', () => {
    const state = stateAt(STEP_INDEX.target)
    const { engine } = act(state, 'fine_tune', { bassDb: 20, trebleDb: -1 })
    expect(engine.setRoomTarget.mock.calls[0][0].fineTune).toEqual({ bassDb: 6, trebleDb: -1 })
    expect(act(state, 'pick_target', { targetId: 'nope' }).taken).toBe(false)
    const movie = { ...state.draft.roomTarget, dialogue: true }
    expect(
      act(state, 'pick_target', { targetId: 'saved:0' }, [{ name: 'Movie night', target: movie }])
        .engine.setRoomTarget,
    ).toHaveBeenCalledWith(movie)
    expect(act(state, 'pick_target', { targetId: 'saved:1' }).taken).toBe(false)
    expect(
      act(state, 'set_addon', { addon: 'night', enabled: true }).engine.setRoomTarget,
    ).toHaveBeenCalledWith(expect.objectContaining({ nightAmount: 1 }))
    expect(act(state, 'set_addon', { addon: 'night' }).taken).toBe(false)
  })

  it('sets the strength preset and rejects unknown values', () => {
    const state = stateAt(STEP_INDEX.strength)
    expect(
      act(state, 'set_strength', { strength: 'gentle' }).engine.setCorrection,
    ).toHaveBeenCalledWith(expect.objectContaining({ strength: 'gentle' }))
    expect(act(state, 'set_strength', { strength: 'max' }).taken).toBe(false)
  })

  it('moves on where the computer would', () => {
    const speakers = (speakerCheck: SurveyState['draft']['speakerCheck']) => {
      const state = stateAt(STEP_INDEX.speakers)
      return { ...state, draft: { ...state.draft, speakerCheck } }
    }
    expect(act(speakers('pending'), 'continue').taken).toBe(false)
    const skipped = speakers('skipped')
    expect(act(skipped, 'continue').engine.next).toHaveBeenCalled()
    expect(surveyRemoteView(skipped, null, null)?.actions).toEqual(['retry', 'continue'])

    const levels = (level: SurveyState['level']) => stateAt(STEP_INDEX.levels, { level })
    expect(act(levels(LEVEL_READINGS['too-quiet']), 'continue').taken).toBe(false)
    expect(act(levels(LEVEL_READINGS.good), 'continue').engine.setLevelState).not.toHaveBeenCalled()
    // Accepted without a test on the computer; an older reading is gone.
    const unchecked = surveyRemoteView(
      stateAt(STEP_INDEX.levels, { level: null, levelAccepted: true }),
      null,
      null,
    )
    expect(unchecked?.actions).toEqual(['retry', 'continue'])
    expect(unchecked?.data).toMatchObject({ prompt: 'No level check' })
    // Keep going, as the card on the computer offers it.
    const noisy = act(levels(LEVEL_READINGS.noisy), 'continue').engine
    expect(noisy.setLevelState).toHaveBeenCalledWith('good')
    expect(noisy.next).toHaveBeenCalled()

    expect(surveyRemoteView(stateAt(STEP_INDEX.area), null, null)?.actions).toContain('continue')
    expect(act(stateAt(STEP_INDEX.target), 'continue').engine.next).toHaveBeenCalled()
    const designed = stateAt(STEP_INDEX.strength, { design: {} as SurveyState['design'] })
    expect(act(designed, 'continue').engine.next).toHaveBeenCalled()
    expect(surveyRemoteView(designed, null, null)?.actions).toContain('continue')
    // Strength moves on only once the correction is designed, as on the Mac.
    expect(act(stateAt(STEP_INDEX.strength), 'continue').taken).toBe(false)
    expect(surveyRemoteView(stateAt(STEP_INDEX.strength), null, null)?.actions).toEqual([
      'set_strength',
    ])
    expect(act(stateAt(STEP_INDEX.measure), 'continue').taken).toBe(false)
    expect(act(stateAt(STEP_INDEX.target, { busy: 'design' }), 'continue').taken).toBe(false)
  })

  it('stops measuring only once enough spots are in', () => {
    expect(act(withCaptured(stateAt(STEP_INDEX.measure), 2), 'stop_here').taken).toBe(false)
    expect(
      act(withCaptured(stateAt(STEP_INDEX.measure), 5), 'stop_here').engine.finishEarly,
    ).toHaveBeenCalled()
  })

  it('leaves the Listen and Apply actions to their steps', () => {
    expect(act(stateAt(STEP_INDEX.listen), 'ab_select', { side: 'a' }).taken).toBe(false)
    expect(act(stateAt(STEP_INDEX.apply), 'keep_previous').taken).toBe(false)
  })
})
