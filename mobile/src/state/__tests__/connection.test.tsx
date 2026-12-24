import { act } from 'react'
import { createRoot } from 'test-renderer'
import * as SecureStore from 'expo-secure-store'

import * as capture from '../../protocol/capture'
import * as audio from '../../protocol/audio'
import * as native from '../../protocol/native'
import { makeMessage } from '../../protocol/messages'
import {
  MockSession,
  NetworkSession,
  SwitchableSession,
  type RemoteSession,
} from '../../protocol/session'
import { AppStateProvider, useApp } from '../AppState'
import { retry } from '../remoteActions'
import {
  STORED,
  advance,
  deliverCaptureRequest,
  joinSurvey,
  dropCurrent,
  mountConnected,
  pendingBackend,
  settle,
  triggerForeground,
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
  inBackground: () => false,
}))

;(globalThis as Record<string, unknown>).IS_REACT_ACT_ENVIRONMENT = true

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
    expect(app.snapshot?.plays).toBe('')
    expect(app.notice).toBe('Desktop disconnected')
    expect(app.surveyView).toBe('idle')

    const sentBefore = transports[0].sent.length
    expect(() => {
      act(() => {
        app.setVolume(12)
        app.setMute(true)
        app.setNeutrafi(false)
        app.bypassHold()
        app.bypassRelease()
        app.switchProfile('missing')
        app.switchOutput('spk')
        app.sendRemoteAction({ surveyId: 'srv_1', revision: 1, action: 'skip' })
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
    expect(app.notice).toMatch(/no longer lists this phone/)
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
    await joinSurvey(harness, transport)
    deliverCaptureRequest(transport, 'pt_001', 's-10')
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

  test('a survey end from the desktop leaves the survey step and clears its view', async () => {
    const { harness, transports } = await mountConnected()
    const { app } = harness
    const transport = transports[0]
    act(() => {
      transport.deliverMessage(
        makeMessage('s-40', 'remote_view', {
          surveyId: 'srv_1',
          revision: 1,
          view: 'listen',
          actions: ['apply'],
          data: { title: 'Listen', side: 'a', labels: { a: 'Before', b: 'After' } },
        }),
      )
    })
    await settle()
    expect(app.remoteView?.view).toBe('listen')
    act(() => {
      transport.deliverMessage(
        makeMessage('s-41', 'survey_ended', {
          surveyId: 'srv_1',
          reason: 'desktop_ended',
        }),
      )
    })
    await settle()
    expect(app.remoteView).toBeNull()
    expect(app.surveyView).toBe('ended')
    expect(app.guidance).toBeNull()
    act(() => harness.root.unmount())
  })

  test('a dropped connection clears the survey step and ignores its actions', async () => {
    const { harness, transports } = await mountConnected()
    const { app } = harness
    const transport = transports[0]
    act(() => {
      transport.deliverMessage(
        makeMessage('s-50', 'remote_view', {
          surveyId: 'srv_1',
          revision: 1,
          view: 'measure',
          actions: ['skip', 'stop_here'],
          data: {
            title: 'Measure',
            status: 'Hold still',
            spots: { captured: 0, min: 3, max: 15 },
            rings: [],
          },
        }),
      )
      transport.deliverMessage(
        makeMessage('s-51', 'position_update', {
          surveyId: 'srv_1',
          xM: 3,
          yM: 2.5,
          uncertaintyM: 0.1,
          tracking: 'ok',
          still: true,
        }),
      )
    })
    await settle()
    expect(app.remoteView?.view).toBe('measure')
    expect(app.remotePosition?.xM).toBe(3)

    const sentBefore = transport.sent.length
    dropCurrent(transports)
    await settle()
    expect(app.remoteView).toBeNull()
    expect(app.remotePosition).toBeNull()
    expect(app.surveyView).toBe('idle')
    expect(app.notice).toBe('Desktop disconnected')
    expect(() => {
      act(() => {
        app.sendRemoteAction({ surveyId: 'srv_1', revision: 1, action: 'skip' })
      })
    }).not.toThrow()
    await settle()
    expect(transport.sent.length).toBe(sentBefore)
    act(() => harness.root.unmount())
  })

  test('the screen stays awake from joining until the survey is done', async () => {
    const { harness, transports } = await mountConnected()
    const { app } = harness
    const keepAwake = native.setKeepAwake as jest.Mock
    const awake = () => keepAwake.mock.lastCall?.[0]
    const join = async () => {
      act(() => app.joinSurvey())
      await settle()
    }
    const show = (revision: number, view: 'measure' | 'listen' | 'done') =>
      act(() =>
        transports[0].deliverMessage(
          makeMessage(`s-6${revision}`, 'remote_view', {
            surveyId: 'srv_1',
            revision,
            view,
            actions: [],
            data: { title: 'Survey' },
          }),
        ),
      )
    keepAwake.mockClear()
    await settle()
    expect(keepAwake).not.toHaveBeenCalled()

    await join()
    expect(awake()).toBe(true)
    show(1, 'measure')
    expect(awake()).toBe(true)
    // The check in the Apply step still needs this phone.
    show(2, 'listen')
    expect(awake()).toBe(true)
    show(3, 'done')
    expect(awake()).toBe(false)
    show(4, 'measure')
    expect(awake()).toBe(true)

    const system = globalThis as {
      __backgroundHandler?: (() => void) | null
      __foregroundHandler?: (() => void) | null
    }
    act(() => system.__backgroundHandler?.())
    expect(awake()).toBe(false)
    act(() => system.__foregroundHandler?.())
    expect(awake()).toBe(true)

    act(() => app.leaveSurvey())
    expect(awake()).toBe(false)
    await join()
    expect(awake()).toBe(true)
    dropCurrent(transports)
    await settle()
    expect(awake()).toBe(false)
    act(() => harness.root.unmount())
  })

  test('the screen stays awake while a sweep is recorded', async () => {
    const { harness, transports } = await mountConnected()
    const { app } = harness
    const keepAwake = native.setKeepAwake as jest.Mock
    const backend = pendingBackend()
    ;(capture.createCaptureBackend as jest.Mock).mockReturnValue(backend)
    const transport = transports[0]
    await joinSurvey(harness, transport)
    deliverCaptureRequest(transport, 'pt_002', 's-20')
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
    const backend = pendingBackend(cancelled)
    ;(capture.createCaptureBackend as jest.Mock).mockReturnValue(backend)
    const transport = transports[0]
    await joinSurvey(harness, transport)
    deliverCaptureRequest(transport, 'pt_003', 's-30')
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

  test('going to the background ends live locating and says why', async () => {
    const { harness } = await mountConnected()
    const interrupt = jest.spyOn(NetworkSession.prototype, 'interruptMicStream')
    const background = () =>
      act(() => {
        ;(globalThis as { __backgroundHandler?: (() => void) | null }).__backgroundHandler?.()
      })
    background()
    expect(interrupt).toHaveBeenCalledTimes(1)
    expect(harness.app.notice).toBeNull()

    interrupt.mockReturnValue(true)
    background()
    expect(harness.app.notice).toMatch(/the microphone stopped because .* went to the background/i)
    act(() => harness.app.sendRemoteAction(retry({ surveyId: 's', revision: 1 })))
    expect(harness.app.notice).toBeNull()
    interrupt.mockRestore()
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
    act(() => app.joinSurvey())
    await settle()
    await advance(29_000)
    expect(app.surveyView).toBe('position')
    await advance(1_000)
    expect(app.surveyView).toBe('idle')
    expect(app.notice).toMatch(/did not start the survey in 30 seconds/)
    expect(transports[0].sent.map((m) => m.type)).toContain('survey_leave')
    act(() => harness.root.unmount())
  })
})
