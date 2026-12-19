import { act } from 'react'
import { createRoot, type Root } from 'test-renderer'
import * as SecureStore from 'expo-secure-store'

import type { ClientTransport } from '../../protocol/client'
import * as capture from '../../protocol/capture'
import * as audio from '../../protocol/audio'
import * as native from '../../protocol/native'
import { encodeMessage, makeMessage, parseMessage } from '../../protocol/messages'
import {
  MockSession,
  NetworkSession,
  SwitchableSession,
  type RemoteSession,
} from '../../protocol/session'
import type { ErrorCode, Message } from '../../protocol/types'
import { AppStateProvider, useApp } from '../AppState'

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
  onAppForeground: (handler: () => void) => {
    const global = globalThis as { __foregroundHandler?: (() => void) | null }
    global.__foregroundHandler = handler
    return () => {
      if (global.__foregroundHandler === handler) global.__foregroundHandler = null
    }
  },
  onAppBackground: (handler: () => void) => {
    const global = globalThis as { __backgroundHandler?: (() => void) | null }
    global.__backgroundHandler = handler
    return () => {
      if (global.__backgroundHandler === handler) global.__backgroundHandler = null
    }
  },
}))

;(globalThis as Record<string, unknown>).IS_REACT_ACT_ENVIRONMENT = true

interface Behavior {
  failOpen: boolean
  deferOpen: boolean
  authError: { code: string; message: string } | null
}

class FakeTransport implements ClientTransport {
  sent: Message[] = []
  closed = false
  private messageHandlers = new Set<(text: string) => void>()
  private closeHandlers = new Set<(reason: string) => void>()
  private resolveOpen: (() => void) | null = null
  private rejectOpen: ((error: Error) => void) | null = null

  constructor(private readonly behavior: Behavior) {}

  open(): Promise<void> {
    if (this.behavior.deferOpen) {
      return new Promise((resolve, reject) => {
        this.resolveOpen = resolve
        this.rejectOpen = reject
      })
    }
    if (this.behavior.failOpen) return Promise.reject(new Error('offline'))
    return Promise.resolve()
  }

  finishOpen(error?: Error): void {
    const reject = this.rejectOpen
    const resolve = this.resolveOpen
    this.rejectOpen = null
    this.resolveOpen = null
    if (error) reject?.(error)
    else resolve?.()
  }

  send(text: string): void {
    if (this.closed) throw new Error('The local socket is not open.')
    const message = parseMessage(text)
    this.sent.push(message)
    if (message.type === 'hello') {
      this.deliver(
        makeMessage('s-1', 'hello_ack', {
          serverName: 'Studio Mac',
          desktopName: 'Studio Mac',
          protocolVersion: 1,
          authMethods: ['pairing_token', 'session_token'],
          capabilities: ['control', 'survey_mic', 'remote_actions'],
        }),
      )
    } else if (message.type === 'auth') {
      if (this.behavior.authError) {
        this.deliver(
          makeMessage('s-2', 'error', {
            code: this.behavior.authError.code as ErrorCode,
            message: this.behavior.authError.message,
            retryable: false,
            replyTo: message.id,
          }),
        )
      } else {
        this.deliver(
          makeMessage('s-2', 'auth_ok', {
            sessionToken: 'st_mock_session_token_0000000000000000',
            expiresInSec: 600,
            desktop: { name: 'Studio Mac', appVersion: '2.4.0' },
            capabilities: ['control', 'survey_mic', 'remote_actions'],
          }),
        )
        this.deliver(
          makeMessage('s-3', 'state', {
            seq: 1,
            volume: 68,
            mute: false,
            correctionEnabled: true,
            bypassed: true,
            profiles: [],
            headroomDb: 4.5,
          }),
        )
      }
    } else if (message.type === 'forget_device') {
      this.deliver(
        makeMessage('s-4', 'ack', {
          replyTo: message.id,
          requestType: 'forget_device',
          ok: true,
        }),
      )
    }
  }

  close(): void {
    this.closed = true
  }

  drop(reason = 'network lost'): void {
    this.closed = true
    for (const handler of this.closeHandlers) handler(reason)
  }

  deliverMessage(message: Message): void {
    this.deliver(message)
  }

  private deliver(message: Message): void {
    const text = encodeMessage(message)
    for (const handler of this.messageHandlers) handler(text)
  }

  onMessage(handler: (text: string) => void): () => void {
    this.messageHandlers.add(handler)
    return () => this.messageHandlers.delete(handler)
  }

  onClose(handler: (reason: string) => void): () => void {
    this.closeHandlers.add(handler)
    return () => this.closeHandlers.delete(handler)
  }
}

interface StoredKeys {
  'neutrafi.remote.pairingToken': string
  'neutrafi.remote.sessionToken': string
  'neutrafi.remote.desktopName': string
  'neutrafi.remote.host': string
  'neutrafi.remote.port': string
  'neutrafi.remote.certificatePin': string
}

const PIN = `sha256:${'a'.repeat(64)}`
const STORED: StoredKeys = {
  'neutrafi.remote.pairingToken': 'pt_mock_pairing_token_0000000000000000',
  'neutrafi.remote.sessionToken': 'st_mock_session_token_0000000000000000',
  'neutrafi.remote.desktopName': 'Studio Mac',
  'neutrafi.remote.host': '192.168.1.24',
  'neutrafi.remote.port': '47931',
  'neutrafi.remote.certificatePin': PIN,
}

interface Harness {
  root: Root
  get app(): ReturnType<typeof useApp>
}

async function settle(turns = 20): Promise<void> {
  for (let index = 0; index < turns; index += 1) {
    await act(async () => {
      await Promise.resolve()
    })
  }
}

async function advance(ms: number): Promise<void> {
  await act(async () => {
    jest.advanceTimersByTime(ms)
  })
  await settle()
}

async function triggerForeground(): Promise<void> {
  await act(async () => {
    ;(globalThis as { __foregroundHandler?: (() => void) | null }).__foregroundHandler?.()
  })
  await settle()
}

async function mountConnected(): Promise<{
  harness: Harness
  transports: FakeTransport[]
  behavior: Behavior
}> {
  const secure = SecureStore as unknown as { __data: Map<string, string> }
  secure.__data.clear()
  for (const [key, value] of Object.entries(STORED)) secure.__data.set(key, value)

  ;(audio.ensureMicPermission as jest.Mock).mockResolvedValue(true)
  const behavior: Behavior = { failOpen: false, deferOpen: false, authError: null }
  const transports: FakeTransport[] = []
  const session = new NetworkSession(() => {
    const transport = new FakeTransport(behavior)
    transports.push(transport)
    return transport
  })

  let app: ReturnType<typeof useApp> | null = null
  function Probe() {
    app = useApp()
    return null
  }
  const appProxy = new Proxy({} as ReturnType<typeof useApp>, {
    get(_target, property) {
      if (!app) throw new Error('app not mounted')
      const value = Reflect.get(app, property)
      return typeof value === 'function' ? value.bind(app) : value
    },
  })

  const root = createRoot()
  act(() => {
    root.render(
      <AppStateProvider session={session}>
        <Probe />
      </AppStateProvider>,
    )
  })
  await settle()
  return {
    harness: {
      root,
      get app() {
        return appProxy
      },
    },
    transports,
    behavior,
  }
}

function dropCurrent(transports: FakeTransport[]): void {
  const current = transports[transports.length - 1]
  act(() => {
    current.drop('network lost')
  })
}

describe('connection loss, offline state and reconnect', () => {
  beforeEach(() => {
    jest.useFakeTimers()
    jest.clearAllMocks()
    ;(audio.ensureMicPermission as jest.Mock).mockResolvedValue(true)
  })

  afterEach(() => {
    jest.useRealTimers()
    ;(globalThis as { __foregroundHandler?: (() => void) | null }).__foregroundHandler = null
  })

  test('the demo desktop connects again after a restart without host or pin', async () => {
    const secure = SecureStore as unknown as { __data: Map<string, string> }
    secure.__data.clear()
    secure.__data.set('neutrafi.remote.pairingToken', STORED['neutrafi.remote.pairingToken'])
    const session: RemoteSession = new MockSession()
    let app: ReturnType<typeof useApp> | null = null
    function Probe() {
      app = useApp()
      return null
    }
    const root = createRoot()
    act(() => {
      root.render(
        <AppStateProvider session={session}>
          <Probe />
        </AppStateProvider>,
      )
    })
    await settle()
    expect(app!.phase).toBe('ready')
    expect(app!.connection).toBe('connected')
    act(() => root.unmount())
  })

  test('a real build restarts into the demo desktop without host or pin', async () => {
    const secure = SecureStore as unknown as { __data: Map<string, string> }
    secure.__data.clear()
    secure.__data.set('neutrafi.remote.pairingToken', STORED['neutrafi.remote.pairingToken'])
    const session: RemoteSession = new SwitchableSession(
      true,
      new NetworkSession(() => {
        throw new Error('demo must not open the network')
      }),
    )
    let app: ReturnType<typeof useApp> | null = null
    function Probe() {
      app = useApp()
      return null
    }
    const root = createRoot()
    act(() => {
      root.render(
        <AppStateProvider session={session}>
          <Probe />
        </AppStateProvider>,
      )
    })
    await settle()
    expect(app!.phase).toBe('ready')
    expect(app!.connection).toBe('connected')
    expect(app!.mode).toBe('mock')
    act(() => root.unmount())
  })

  test('a real build runs the demo and Forget leaves it', async () => {
    const session = new SwitchableSession(true, new NetworkSession())
    let app: ReturnType<typeof useApp> | null = null
    function Probe() {
      app = useApp()
      return null
    }
    const root = createRoot()
    act(() => {
      root.render(
        <AppStateProvider session={session}>
          <Probe />
        </AppStateProvider>,
      )
    })
    await settle()
    await act(async () => {
      await app!.pair({ demo: true })
    })
    await settle()
    expect(app!.phase).toBe('ready')
    expect(app!.mode).toBe('mock')
    expect(session.mode).toBe('mock')
    await act(async () => {
      await app!.forget()
    })
    await settle()
    expect(app!.phase).toBe('pair')
    expect(session.mode).toBe('network')
    act(() => root.unmount())
  })

  test('a dropped socket makes the app offline, clears bypass and stops commands', async () => {
    const { harness, transports } = await mountConnected()
    const { app } = harness
    expect(app.connection).toBe('connected')
    expect(app.snapshot?.bypassed).toBe(true)

    dropCurrent(transports)
    await settle()

    expect(app.connection).toBe('offline')
    expect(app.snapshot?.volume).toBe(68)
    expect(app.snapshot?.bypassed).toBe(false)
    expect(app.notice).toBe('Desktop disconnected')
    expect(app.surveyView).toBe('idle')

    const sentBefore = transports[0].sent.length
    expect(() => {
      act(() => {
        app.setVolume(12)
        app.setMute(true)
        app.setCorrection(false)
        app.bypassHold()
        app.bypassRelease()
        app.switchProfile('missing')
        app.nextPoint()
        app.redoPoint()
        app.leaveSurvey()
        app.joinSurvey()
      })
    }).not.toThrow()
    await settle()
    expect(transports[0].sent.length).toBe(sentBefore)
    act(() => harness.root.unmount())
  })

  test('a permission prompt that finishes after a drop does not join or throw', async () => {
    const { harness, transports } = await mountConnected()
    const { app } = harness
    let resolvePermission!: (granted: boolean) => void
    ;(audio.ensureMicPermission as jest.Mock).mockReturnValue(
      new Promise<boolean>((resolve) => {
        resolvePermission = resolve
      }),
    )
    const transport = transports[0]
    const sentBefore = transport.sent.length
    act(() => {
      app.joinSurvey()
    })
    await settle()
    dropCurrent(transports)
    await settle()
    await act(async () => {
      resolvePermission(true)
    })
    await settle()
    expect(app.surveyView).toBe('idle')
    expect(app.notice).toBe('Desktop disconnected')
    expect(transport.sent.slice(sentBefore).some((message) => message.type === 'survey_join')).toBe(
      false,
    )
    act(() => harness.root.unmount())
  })

  test('reconnects after 1, 2, 5, 10, then every 20 seconds', async () => {
    const { harness, transports, behavior } = await mountConnected()
    const { app } = harness
    behavior.failOpen = true
    dropCurrent(transports)
    await settle()
    expect(app.connection).toBe('offline')
    expect(transports).toHaveLength(1)

    const steps: Array<[number, number]> = [
      [1_000, 2],
      [2_000, 3],
      [5_000, 4],
      [10_000, 5],
      [20_000, 6],
      [20_000, 7],
    ]
    for (const [delay, expectedCount] of steps) {
      await advance(delay - 1)
      expect(transports).toHaveLength(expectedCount - 1)
      expect(app.connection).toBe('offline')
      await advance(1)
      expect(transports).toHaveLength(expectedCount)
      expect(app.connection).toBe('offline')
    }
    act(() => harness.root.unmount())
  })

  test('never runs two reconnect attempts at the same time', async () => {
    const { harness, transports, behavior } = await mountConnected()
    const { app } = harness
    behavior.deferOpen = true
    dropCurrent(transports)
    await settle()
    await advance(1_000)
    expect(transports).toHaveLength(2)
    expect(app.connection).toBe('connecting')

    act(() => {
      void app.reconnect()
    })
    await triggerForeground()
    await advance(30_000)
    expect(transports).toHaveLength(2)
    expect(app.connection).toBe('connecting')

    await act(async () => {
      transports[1].finishOpen(new Error('offline'))
    })
    await settle()
    expect(app.connection).toBe('offline')
    await advance(2_000)
    expect(transports).toHaveLength(3)
    act(() => harness.root.unmount())
  })

  test('foreground retries at once instead of waiting for the timer', async () => {
    const { harness, transports, behavior } = await mountConnected()
    const { app } = harness
    behavior.failOpen = true
    dropCurrent(transports)
    await settle()
    expect(transports).toHaveLength(1)
    expect(app.connection).toBe('offline')

    await triggerForeground()
    expect(transports).toHaveLength(2)
    expect(app.connection).toBe('offline')
    act(() => harness.root.unmount())
  })

  test('an explicit refusal stops retries and clears the stored pairing', async () => {
    const { harness, transports, behavior } = await mountConnected()
    const { app } = harness
    behavior.authError = { code: 'pairing_invalid', message: 'This phone was removed.' }
    dropCurrent(transports)
    await settle()
    await advance(1_000)
    await settle(30)

    expect(transports).toHaveLength(2)
    expect(app.phase).toBe('pair')
    expect(app.connection).toBe('offline')
    expect(app.pairingError).toMatch(/no longer lists this phone/)
    const secure = SecureStore as unknown as { __data: Map<string, string> }
    expect(secure.__data.size).toBe(0)
    await advance(120_000)
    expect(transports).toHaveLength(2)
    act(() => harness.root.unmount())
  })

  test('forget stops retries', async () => {
    const { harness, transports } = await mountConnected()
    const { app } = harness
    dropCurrent(transports)
    await settle()
    await act(async () => {
      await app.forget()
    })
    await settle()
    expect(app.phase).toBe('pair')
    await advance(120_000)
    expect(transports).toHaveLength(1)
    act(() => harness.root.unmount())
  })

  test('a drop during capture cancels the recorder and discards the partial point', async () => {
    const { harness, transports } = await mountConnected()
    const { app } = harness
    let resolveRecording!: (samples: Float32Array) => void
    const cancelled = jest.fn(() => {
      resolveRecording(new Float32Array(0))
    })
    const backend = {
      record: jest.fn(
        () =>
          new Promise<Float32Array>((resolve) => {
            resolveRecording = resolve
          }),
      ),
      cancel: cancelled,
    }
    ;(capture.createCaptureBackend as jest.Mock).mockReturnValue(backend)

    const transport = transports[0]
    act(() => {
      transport.deliverMessage(
        makeMessage('s-10', 'remote_view', {
          surveyId: 'srv_1',
          revision: 1,
          view: 'measure',
          actions: ['start_capture'],
          data: { title: 'Measure' },
        }),
      )
      transport.deliverMessage(
        makeMessage('s-11', 'capture_request', {
          surveyId: 'srv_1',
          pointId: 'pt_001',
          durationMs: 7_000,
          sampleRateHz: 48_000,
          channels: 1,
          encoding: 'f32le',
          maxChunkBytes: 65_536,
        }),
      )
    })
    await settle(30)
    expect(backend.record).toHaveBeenCalled()
    expect(app.surveyView).toBe('capturing')

    const sentBeforeDrop = transport.sent.length
    dropCurrent(transports)
    await settle(30)

    expect(cancelled).toHaveBeenCalled()
    expect(app.surveyView).toBe('idle')
    expect(app.captureRequest).toBeNull()
    expect(app.captureProgress).toBe(0)
    expect(app.remoteView).toBeNull()
    expect(app.notice).toBe('Desktop disconnected')
    expect(
      transport.sent.slice(sentBeforeDrop).some((message) => message.type === 'capture_upload'),
    ).toBe(false)
    act(() => harness.root.unmount())
  })

  test('the screen stays awake only while a sweep is recorded', async () => {
    const { harness, transports } = await mountConnected()
    const { app } = harness
    const keepAwake = native.setKeepAwake as jest.Mock
    const backend = {
      record: jest.fn(() => new Promise<Float32Array>(() => undefined)),
      cancel: jest.fn(),
    }
    ;(capture.createCaptureBackend as jest.Mock).mockReturnValue(backend)
    const transport = transports[0]
    act(() => {
      transport.deliverMessage(
        makeMessage('s-20', 'remote_view', {
          surveyId: 'srv_1',
          revision: 1,
          view: 'measure',
          actions: ['start_capture'],
          data: { title: 'Measure' },
        }),
      )
      transport.deliverMessage(
        makeMessage('s-21', 'capture_request', {
          surveyId: 'srv_1',
          pointId: 'pt_002',
          durationMs: 7_000,
          sampleRateHz: 48_000,
          channels: 1,
          encoding: 'f32le',
          maxChunkBytes: 65_536,
        }),
      )
    })
    await settle(30)
    expect(app.surveyView).toBe('capturing')
    expect(keepAwake).toHaveBeenLastCalledWith(true)
    act(() => harness.root.unmount())
    expect(keepAwake).toHaveBeenLastCalledWith(false)
  })

  test('going to the background cancels the capture, leaves the survey and says why', async () => {
    const { harness, transports } = await mountConnected()
    const { app } = harness
    const cancelled = jest.fn()
    const backend = {
      record: jest.fn(() => new Promise<Float32Array>(() => undefined)),
      cancel: cancelled,
    }
    ;(capture.createCaptureBackend as jest.Mock).mockReturnValue(backend)
    const transport = transports[0]
    act(() => {
      transport.deliverMessage(
        makeMessage('s-30', 'remote_view', {
          surveyId: 'srv_1',
          revision: 1,
          view: 'measure',
          actions: ['start_capture'],
          data: { title: 'Measure' },
        }),
      )
      transport.deliverMessage(
        makeMessage('s-31', 'capture_request', {
          surveyId: 'srv_1',
          pointId: 'pt_003',
          durationMs: 7_000,
          sampleRateHz: 48_000,
          channels: 1,
          encoding: 'f32le',
          maxChunkBytes: 65_536,
        }),
      )
    })
    await settle(30)
    expect(app.surveyView).toBe('capturing')

    const sentBefore = transport.sent.length
    act(() => {
      ;(globalThis as { __backgroundHandler?: (() => void) | null }).__backgroundHandler?.()
    })
    await settle(30)

    expect(cancelled).toHaveBeenCalled()
    expect(transport.sent.slice(sentBefore).map((message) => message.type)).toContain(
      'survey_leave',
    )
    expect(app.surveyView).toBe('idle')
    expect(app.captureRequest).toBeNull()
    expect(app.notice).toMatch(/went to the background/)
    act(() => harness.root.unmount())
  })

  test('a refused microphone stops the join, says why and offers Settings', async () => {
    const { harness, transports } = await mountConnected()
    const { app } = harness
    ;(audio.ensureMicPermission as jest.Mock).mockResolvedValue(false)
    const transport = transports[0]
    const sentBefore = transport.sent.length
    act(() => {
      app.joinSurvey()
    })
    await settle()

    expect(transport.sent.slice(sentBefore).some((message) => message.type === 'survey_join')).toBe(
      false,
    )
    expect(app.surveyView).toBe('idle')
    expect(app.micBlocked).toBe(true)
    expect(app.notice).toMatch(/Microphone access is off/)
    act(() => harness.root.unmount())
  })

  test('a desktop that never sends guidance returns the phone to join after 30 seconds', async () => {
    const { harness, transports } = await mountConnected()
    const { app } = harness
    act(() => {
      app.joinSurvey()
    })
    await settle()
    expect(app.surveyView).toBe('position')
    expect(app.guidance).toBeNull()

    await advance(29_000)
    expect(app.surveyView).toBe('position')
    await advance(1_000)
    expect(app.surveyView).toBe('idle')
    expect(app.notice).toMatch(/did not start the survey in 30 seconds/)
    expect(transports[0].sent.some((message) => message.type === 'survey_leave')).toBe(true)
    act(() => harness.root.unmount())
  })
})
