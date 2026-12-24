import { act } from 'react'
import { createRoot, type Root } from 'test-renderer'
import * as SecureStore from 'expo-secure-store'

import type { ClientTransport } from '../../protocol/client'
import * as audio from '../../protocol/audio'
import { encodeMessage, makeMessage, parseMessage } from '../../protocol/messages'
import { NetworkSession } from '../../protocol/session'
import type { ErrorCode, Message } from '../../protocol/types'
import { codeStep, PHONE_NONCE } from '../../protocol/__tests__/codeDesktop'
import { joinAnswer } from '../../protocol/__tests__/surveyDesktop'
import { AppStateProvider, useApp } from '../AppState'

export interface Behavior {
  failOpen: boolean
  deferOpen: boolean
  authError: { code: string; message: string } | null
  /** Another commitment than the one that belongs to the desktop's nonce. */
  commitment?: string
  /** The computer has not allowed the phone yet; `signIn` does. */
  waitsForAllow?: boolean
}

export class FakeTransport implements ClientTransport {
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
    const step = this.behavior.authError ? null : codeStep(message, this.behavior.commitment)
    if (step) {
      this.deliver(step)
    } else if (message.type === 'pairing_confirm') {
      if (!this.behavior.waitsForAllow) this.signIn()
    } else if (message.type === 'hello') {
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
        this.signIn()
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

  signIn(): void {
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
        neutrafiEnabled: true,
        bypassed: true,
        plays: 'Original sound',
        profiles: [],
        headroomDb: 4.5,
      }),
    )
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

const PIN = `sha256:${'a'.repeat(64)}`
export const STORED: Record<string, string> = {
  'neutrafi.remote.pairingToken': 'pt_mock_pairing_token_0000000000000000',
  'neutrafi.remote.sessionToken': 'st_mock_session_token_0000000000000000',
  'neutrafi.remote.desktopName': 'Studio Mac',
  'neutrafi.remote.host': '192.168.1.24',
  'neutrafi.remote.port': '47931',
  'neutrafi.remote.certificatePin': PIN,
}

export interface Harness {
  root: Root
  get app(): ReturnType<typeof useApp>
}

export async function settle(turns = 20): Promise<void> {
  for (let index = 0; index < turns; index += 1) {
    await act(async () => {
      await Promise.resolve()
    })
  }
}

export async function advance(ms: number): Promise<void> {
  await act(async () => {
    jest.advanceTimersByTime(ms)
  })
  await settle()
}

export async function triggerForeground(): Promise<void> {
  await act(async () => {
    ;(globalThis as { __foregroundHandler?: (() => void) | null }).__foregroundHandler?.()
  })
  await settle()
}

/** The app with `stored` in the secure store: connected, or on the Pair screen without a pairing. */
export async function mountConnected(stored = STORED): Promise<{
  harness: Harness
  transports: FakeTransport[]
  behavior: Behavior
}> {
  const secure = SecureStore as unknown as { __data: Map<string, string> }
  secure.__data.clear()
  for (const [key, value] of Object.entries(stored)) secure.__data.set(key, value)

  ;(audio.ensureMicPermission as jest.Mock).mockResolvedValue(true)
  const behavior: Behavior = { failOpen: false, deferOpen: false, authError: null }
  const transports: FakeTransport[] = []
  const session = new NetworkSession(
    () => {
      const transport = new FakeTransport(behavior)
      transports.push(transport)
      return transport
    },
    () => PHONE_NONCE,
  )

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

/** A recorder that never finishes, so the capture stays in progress. */
export function pendingBackend(cancel: () => void = jest.fn()) {
  return { record: jest.fn(() => new Promise<Float32Array>(() => undefined)), cancel }
}

/** Tap Join, and let the desktop take this phone into the survey `srv_1`. */
export async function joinSurvey(harness: Harness, transport: FakeTransport): Promise<void> {
  act(() => harness.app.joinSurvey())
  await settle()
  act(() => joinAnswer(transport.sent).forEach((message) => transport.deliverMessage(message)))
}

export function deliverCaptureRequest(transport: FakeTransport, pointId: string, id: string): void {
  act(() => {
    transport.deliverMessage(
      makeMessage(`${id}a`, 'remote_view', {
        surveyId: 'srv_1',
        revision: 1,
        view: 'measure',
        actions: ['start_capture'],
        data: { title: 'Measure' },
      }),
    )
    transport.deliverMessage(
      makeMessage(`${id}b`, 'capture_request', {
        surveyId: 'srv_1',
        pointId,
        durationMs: 7_000,
        sampleRateHz: 48_000,
        channels: 1,
        encoding: 'f32le',
        maxChunkBytes: 65_536,
      }),
    )
  })
}

export function dropCurrent(transports: FakeTransport[]): void {
  const current = transports[transports.length - 1]
  act(() => {
    current.drop('network lost')
  })
}
