import { readFileSync } from 'fs'
import { join } from 'path'
import { act } from 'react'

import * as capture from '../../protocol/capture'
import * as audio from '../../protocol/audio'
import { makeMessage, parseMessage } from '../../protocol/messages'
import type { ErrorCode } from '../../protocol/types'
import { inBackground } from '../foreground'
import {
  advance,
  deliverCaptureRequest,
  joinSurvey,
  mountConnected,
  settle,
  type FakeTransport,
} from './connectionHarness'

jest.mock('expo-secure-store', () => {
  const data = new Map<string, string>()
  return {
    __data: data,
    getItemAsync: jest.fn(async (key: string) => data.get(key) ?? null),
    setItemAsync: jest.fn(async (key: string, value: string) => {
      data.set(key, value)
    }),
    deleteItemAsync: jest.fn(async (key: string) => {
      data.delete(key)
    }),
  }
})

jest.mock('../../protocol/audio', () => ({
  ensureMicPermission: jest.fn(async () => true),
}))

jest.mock('../../protocol/native', () => ({
  ...jest.requireActual('../../protocol/native'),
  setKeepAwake: jest.fn(),
}))

jest.mock('../../protocol/capture', () => ({
  ...jest.requireActual('../../protocol/capture'),
  createCaptureBackend: jest.fn(),
}))

jest.mock('../foreground', () => ({
  onAppForeground: () => () => undefined,
  onAppBackground: () => () => undefined,
  inBackground: jest.fn(() => false),
}))

;(globalThis as Record<string, unknown>).IS_REACT_ACT_ENVIRONMENT = true

/** A recorder that finishes, or fails, when the test says so; each capture gets a new one. */
interface Recorder {
  cancel: jest.Mock
  finish: () => Promise<void>
  fail: () => Promise<void>
}

const recorders: Recorder[] = []

function nextRecorder() {
  let resolve!: (samples: Float32Array) => void
  let reject!: (error: Error) => void
  const samples = new Promise<Float32Array>((onResolve, onReject) => {
    resolve = onResolve
    reject = onReject
  })
  const cancel = jest.fn()
  recorders.push({
    cancel,
    finish: () => act(async () => resolve(new Float32Array(480).fill(0.1))),
    fail: () => act(async () => reject(new Error('The microphone is in use.'))),
  })
  return { record: () => samples, cancel }
}

function deliverError(transport: FakeTransport, code: ErrorCode, replyTo?: string): void {
  act(() =>
    transport.deliverMessage(
      makeMessage('s-err', 'error', {
        code,
        message: 'The desktop cancelled this capture.',
        retryable: true,
        ...(replyTo ? { replyTo } : {}),
      }),
    ),
  )
}

const uploadedPoints = (transport: FakeTransport) =>
  transport.sent.flatMap((message) =>
    message.type === 'capture_upload' ? [message.payload.pointId] : [],
  )

async function recording(pointId = 'pt_001') {
  const mounted = await mountConnected()
  const transport = mounted.transports[0]
  await joinSurvey(mounted.harness, transport)
  deliverCaptureRequest(transport, pointId, 's-10')
  await settle(30)
  expect(mounted.harness.app.surveyView).toBe('capturing')
  return { ...mounted, transport, app: mounted.harness.app }
}

describe('a recording on this phone', () => {
  beforeEach(() => {
    jest.useFakeTimers()
    jest.clearAllMocks()
    recorders.length = 0
    ;(capture.createCaptureBackend as jest.Mock).mockImplementation(nextRecorder)
  })

  afterEach(() => jest.useRealTimers())

  test('uploads when nobody stops it', async () => {
    const { harness, transport } = await recording()
    await recorders[0].finish()
    expect(uploadedPoints(transport)).toEqual(['pt_001'])
    act(() => harness.root.unmount())
  })

  test('stops when the desktop ends the survey', async () => {
    const { harness, transport, app } = await recording()
    act(() =>
      transport.deliverMessage(
        makeMessage('s-20', 'survey_ended', { surveyId: 'srv_1', reason: 'desktop_ended' }),
      ),
    )
    expect(recorders[0].cancel).toHaveBeenCalled()
    await recorders[0].finish()
    expect(uploadedPoints(transport)).toEqual([])
    expect(app.surveyView).toBe('ended')
    act(() => harness.root.unmount())
  })

  test('stops when this phone leaves the survey', async () => {
    const { harness, transport, app } = await recording()
    act(() => app.leaveSurvey())
    expect(recorders[0].cancel).toHaveBeenCalled()
    await recorders[0].finish()
    expect(uploadedPoints(transport)).toEqual([])
    expect(app.surveyView).toBe('idle')
    act(() => harness.root.unmount())
  })

  test('stops when the desktop cancels the capture, and waits for the next one', async () => {
    const { harness, transport, app } = await recording()
    deliverError(transport, 'capture_rejected')
    expect(recorders[0].cancel).toHaveBeenCalled()
    expect(app.surveyView).toBe('position')
    expect(app.captureRequest).toBeNull()

    deliverCaptureRequest(transport, 'pt_001b', 's-30')
    await settle(30)
    expect(app.surveyView).toBe('capturing')
    await recorders[0].finish()
    expect(app.surveyView).toBe('capturing')
    await recorders[1].finish()
    expect(uploadedPoints(transport)).toEqual(['pt_001b'])
    act(() => harness.root.unmount())
  })

  test('is over when the desktop refuses a part of its upload', async () => {
    const { harness, transport, app } = await recording()
    await recorders[0].finish()
    const upload = transport.sent.find((message) => message.type === 'capture_upload')
    deliverError(transport, 'invalid_argument', upload?.id)
    expect(app.surveyView).toBe('position')
    expect(app.captureRequest).toBeNull()
    act(() => harness.root.unmount())
  })

  test('goes on when the desktop refuses something else', async () => {
    const { harness, transport, app } = await recording()
    deliverError(transport, 'not_available', 'm-volume')
    expect(recorders[0].cancel).not.toHaveBeenCalled()
    expect(app.surveyView).toBe('capturing')
    act(() => harness.root.unmount())
  })

  test('tells the desktop when it is cancelled here', async () => {
    const { harness, transport, app } = await recording()
    act(() => app.cancelCapture())
    expect(recorders[0].cancel).toHaveBeenCalled()
    expect(transport.sent.at(-1)?.type).toBe('survey_leave')
    expect(app.surveyView).toBe('idle')
    expect(app.notice).toMatch(/Join the survey again/)
    act(() => harness.root.unmount())
  })

  test('tells the desktop when the microphone fails', async () => {
    const { harness, transport, app } = await recording()
    await recorders[0].fail()
    await settle()
    expect(transport.sent.at(-1)?.type).toBe('survey_leave')
    expect(app.surveyView).toBe('idle')
    expect(app.notice).toBe('The microphone is in use.')
    act(() => harness.root.unmount())
  })

  test('never starts when the survey is left during the permission prompt', async () => {
    let answer!: (granted: boolean) => void
    const { harness, transports } = await mountConnected()
    await joinSurvey(harness, transports[0])
    ;(audio.ensureMicPermission as jest.Mock).mockReturnValue(
      new Promise<boolean>((resolve) => (answer = resolve)),
    )
    deliverCaptureRequest(transports[0], 'pt_001', 's-10')
    await settle(30)
    act(() => harness.app.leaveSurvey())
    await act(async () => answer(true))
    await settle(30)
    expect(harness.app.surveyView).toBe('idle')
    expect(transports[0].sent.map((message) => message.type)).not.toContain('capture_ready')
    act(() => harness.root.unmount())
  })
})

describe('a capture that cannot start', () => {
  beforeEach(() => {
    jest.useFakeTimers()
    jest.clearAllMocks()
    recorders.length = 0
    ;(capture.createCaptureBackend as jest.Mock).mockImplementation(nextRecorder)
  })

  afterEach(() => {
    ;(audio.ensureMicPermission as jest.Mock).mockResolvedValue(true)
    jest.useRealTimers()
  })

  test('without a join does not touch the microphone, whatever the desktop shows', async () => {
    const { harness, transports } = await mountConnected()
    ;(audio.ensureMicPermission as jest.Mock).mockClear()
    deliverCaptureRequest(transports[0], 'pt_001', 's-10')
    await settle(30)
    expect(audio.ensureMicPermission).not.toHaveBeenCalled()
    expect(recorders).toHaveLength(0)
    expect(harness.app.captureRequest).toBeNull()
    act(() => harness.root.unmount())
  })

  test('in the background leaves the survey and records nothing', async () => {
    const { harness, transports } = await mountConnected()
    await joinSurvey(harness, transports[0])
    ;(inBackground as jest.Mock).mockReturnValueOnce(true)
    deliverCaptureRequest(transports[0], 'pt_001', 's-10')
    await settle(30)
    expect(recorders).toHaveLength(0)
    const sent = transports[0].sent.map((message) => message.type)
    expect(sent).not.toContain('capture_ready')
    expect(sent.at(-1)).toBe('survey_leave')
    expect(harness.app.surveyView).toBe('idle')
    expect(harness.app.notice).toMatch(/went to the background/)
    act(() => harness.root.unmount())
  })

  test('without microphone access tells the desktop and says how to go on', async () => {
    const { harness, transports } = await mountConnected()
    await joinSurvey(harness, transports[0])
    ;(audio.ensureMicPermission as jest.Mock).mockResolvedValue(false)
    deliverCaptureRequest(transports[0], 'pt_001', 's-10')
    await settle(30)
    expect(transports[0].sent.at(-1)?.type).toBe('survey_leave')
    expect(harness.app.surveyView).toBe('idle')
    expect(harness.app.micBlocked).toBe(true)
    expect(harness.app.notice).toMatch(/Turn it on in Settings, then join the survey again/)
    act(() => harness.root.unmount())
  })
})

describe('a refused join', () => {
  beforeEach(() => jest.useFakeTimers())
  afterEach(() => jest.useRealTimers())

  test('is over at once, and its reason stays', async () => {
    const { harness, transports } = await mountConnected()
    act(() => harness.app.joinSurvey())
    await settle()
    expect(harness.app.surveyView).toBe('position')
    const join = transports[0].sent.find((message) => message.type === 'survey_join')
    deliverError(transports[0], 'permission_denied', join!.id)
    expect(harness.app.surveyView).toBe('idle')
    const reason = harness.app.notice
    expect(reason).toBe('The desktop cancelled this capture.')
    await advance(31_000)
    expect(harness.app.notice).toBe(reason)
    act(() => harness.root.unmount())
  })
})

describe('desktop messages out of order', () => {
  beforeEach(() => jest.useFakeTimers())
  afterEach(() => jest.useRealTimers())

  const state = (seq: number, volume: number) =>
    makeMessage(`s-${seq}`, 'state', {
      seq,
      volume,
      mute: false,
      neutrafiEnabled: true,
      bypassed: false,
      plays: 'Studio room',
      profiles: [],
      headroomDb: 4.5,
    })

  test('an older state does not replace a newer one, and a new connection starts over', async () => {
    const { harness, transports } = await mountConnected()
    act(() => {
      transports[0].deliverMessage(state(9, 40))
      transports[0].deliverMessage(state(8, 90))
    })
    expect(harness.app.snapshot?.volume).toBe(40)

    act(() => transports[0].drop())
    await advance(1_000)
    expect(harness.app.snapshot).toMatchObject({ seq: 1, volume: 68 })
    act(() => harness.root.unmount())
  })

  test('what the desktop sent before it heard of the leave does not reopen the survey', async () => {
    const { harness, transports } = await mountConnected()
    const transport = transports[0]
    const view = (id: string, surveyId: string) =>
      makeMessage(id, 'remote_view', {
        surveyId,
        revision: 1,
        view: 'measure',
        actions: ['start_capture'],
        data: { title: 'Measure' },
      })
    const guidance = parseMessage(
      readFileSync(
        join(__dirname, '../../../../docs/protocol/examples/position_guidance.json'),
        'utf8',
      ),
    )
    act(() => {
      harness.app.leaveSurvey()
      transport.deliverMessage(guidance)
      transport.deliverMessage(view('s-50', 'srv_1'))
    })
    deliverError(transport, 'capture_rejected')
    const { remoteView, surveyView, notice } = harness.app
    expect({ remoteView, surveyView, notice }).toEqual({
      remoteView: null,
      surveyView: 'idle',
      notice: null,
    })

    act(() => harness.app.joinSurvey())
    await settle()
    act(() => {
      transport.deliverMessage(
        makeMessage('s-51', 'ack', {
          replyTo: transport.sent.find((message) => message.type === 'survey_leave')!.id,
          requestType: 'survey_leave',
          ok: true,
        }),
      )
      transport.deliverMessage(view('s-52', 'srv_2'))
    })
    expect(harness.app.remoteView?.surveyId).toBe('srv_2')
    act(() => harness.root.unmount())
  })
})

describe('pairing another desktop', () => {
  beforeEach(() => jest.useFakeTimers())
  afterEach(() => jest.useRealTimers())

  test('that fails keeps the desktop this phone was paired with', async () => {
    const { harness, transports, behavior } = await mountConnected()
    act(() => harness.app.openPair())
    behavior.authError = { code: 'pairing_invalid', message: 'That code is wrong.' }
    await act(async () => {
      await harness.app.pair({
        code: '901234',
        host: '192.168.1.60',
        fingerprint: `sha256:${'b'.repeat(64)}`,
      })
    })
    expect(harness.app.showPair).toBe(true)
    expect(harness.app.pairingError).toMatch(/code/i)
    expect(harness.app.phase).toBe('ready')

    behavior.authError = null
    await advance(1_000)
    expect(transports).toHaveLength(3)
    expect(harness.app.connection).toBe('connected')
    act(() => harness.root.unmount())
  })
})
