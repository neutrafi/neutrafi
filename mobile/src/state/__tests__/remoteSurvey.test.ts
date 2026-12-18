import type {
  CaptureRequest,
  PositionUpdate,
  RemoteView,
  RemoteViewCopy,
} from '../../protocol/types'
import {
  initialRemoteSurvey,
  remoteSurveyReducer,
  shouldAutoCapture,
  type RemoteSurveyState,
} from '../remoteSurvey'

// Test fixture: the view id and data are overridden together by callers that
// vary the id, so the object is asserted to a RemoteView here.
const view = (
  over: Partial<Omit<RemoteView, 'data'>> & { data?: RemoteViewCopy } = {},
): RemoteView =>
  ({
    surveyId: 'srv_1',
    revision: 1,
    view: 'measure',
    actions: ['skip'],
    data: { title: 'Measure' },
    ...over,
  }) as RemoteView

const position = (over: Partial<PositionUpdate> = {}): PositionUpdate => ({
  surveyId: 'srv_1',
  xM: 3,
  yM: 2.5,
  uncertaintyM: 0.08,
  tracking: 'ok',
  still: false,
  ...over,
})

const reduce = (events: Parameters<typeof remoteSurveyReducer>[1][]): RemoteSurveyState =>
  events.reduce(remoteSurveyReducer, initialRemoteSurvey)

describe('remote survey view state', () => {
  test('a newer revision replaces the current view', () => {
    const state = reduce([
      { type: 'view', view: view({ revision: 1 }) },
      { type: 'view', view: view({ revision: 2, data: { title: 'Measure again' } }) },
    ])
    expect(state.view?.revision).toBe(2)
    expect(state.view?.data.title).toBe('Measure again')
    expect(state.surveyId).toBe('srv_1')
  })

  test('an older revision never replaces the current view', () => {
    const state = reduce([
      { type: 'view', view: view({ revision: 5 }) },
      { type: 'view', view: view({ revision: 4 }) },
    ])
    expect(state.view?.revision).toBe(5)
  })

  test('views for another survey are ignored', () => {
    const state = reduce([
      { type: 'view', view: view({ surveyId: 'srv_1', revision: 1 }) },
      { type: 'view', view: view({ surveyId: 'srv_2', revision: 9 }) },
      { type: 'position', position: position({ surveyId: 'srv_2' }) },
    ])
    expect(state.surveyId).toBe('srv_1')
    expect(state.view?.surveyId).toBe('srv_1')
    expect(state.position).toBeNull()
  })

  test('the latest position dot is kept', () => {
    const state = reduce([
      { type: 'view', view: view({ revision: 1 }) },
      { type: 'position', position: position({ xM: 3.1 }) },
      { type: 'position', position: position({ xM: 3.2, still: true }) },
    ])
    expect(state.position?.xM).toBe(3.2)
    expect(state.position?.still).toBe(true)
  })

  test('leaving the survey clears the view and the dot', () => {
    const state = reduce([
      { type: 'view', view: view({ revision: 1 }) },
      { type: 'position', position: position() },
      { type: 'leave' },
    ])
    expect(state).toEqual(initialRemoteSurvey)
  })
})

describe('shouldAutoCapture', () => {
  const request = (): CaptureRequest => ({
    surveyId: 'srv_1',
    pointId: 'p0',
    durationMs: 9000,
    sampleRateHz: 48000,
    channels: 1,
    encoding: 'f32le',
    maxChunkBytes: 65536,
  })

  it('records a desktop request on its own while the desktop drives the survey', () => {
    const first = request()
    expect(
      shouldAutoCapture({ view: view(), request: first, capturing: false, lastStarted: null }),
    ).toBe(true)
    // The same request never starts twice; a retry is a new request.
    expect(
      shouldAutoCapture({ view: view(), request: first, capturing: false, lastStarted: first }),
    ).toBe(false)
    expect(
      shouldAutoCapture({ view: view(), request: request(), capturing: false, lastStarted: first }),
    ).toBe(true)
  })

  it('records on its own only while the desktop leads Measure or Apply', () => {
    const input = (id: RemoteView['view']) => ({
      view: view({ view: id }),
      request: request(),
      capturing: false,
      lastStarted: null,
    })
    expect(shouldAutoCapture(input('measure'))).toBe(true)
    expect(shouldAutoCapture(input('apply'))).toBe(true)
    // A request that arrives on any other step waits for a tap.
    expect(shouldAutoCapture(input('speakers'))).toBe(false)
    expect(shouldAutoCapture(input('area'))).toBe(false)
    expect(shouldAutoCapture(input('results'))).toBe(false)
  })

  it('starts one recording per request', () => {
    const requests = [request(), request()]
    let lastStarted: CaptureRequest | null = null
    let started = 0
    // Each request is seen on several renders, while idle and while capturing.
    for (const current of [requests[0], requests[0], requests[1], requests[1]]) {
      for (const capturing of [false, true, false]) {
        if (shouldAutoCapture({ view: view(), request: current, capturing, lastStarted })) {
          lastStarted = current
          started += 1
        }
      }
    }
    expect(started).toBe(2)
  })

  it('waits for a tap without a remote view, and never interrupts a capture', () => {
    expect(
      shouldAutoCapture({ view: null, request: request(), capturing: false, lastStarted: null }),
    ).toBe(false)
    expect(
      shouldAutoCapture({ view: view(), request: request(), capturing: true, lastStarted: null }),
    ).toBe(false)
    expect(
      shouldAutoCapture({ view: view(), request: null, capturing: false, lastStarted: null }),
    ).toBe(false)
  })
})
