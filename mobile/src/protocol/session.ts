/**
 * The app-facing session seam: MockServer for Expo Go/tests, or a real
 * pinned-TLS NFRP client for a development build.
 *
 * Screens only see `RemoteSession`, so switching transport does not change the
 * control or survey flow. The network implementation uses `ProtocolClient`
 * over `PinnedWebSocketTransport`; the certificate pin is mandatory.
 */
import { Platform } from 'react-native'

import { TRANSPORT_MODE } from '../config'
import { ProtocolClient, type ClientTransport } from './client'
import { captureReadyMessage, encodeMessage } from './messages'
import {
  MOCK_DESKTOP_NAME,
  MOCK_PAIRING_TOKEN,
  MOCK_SESSION_TOKEN,
  MockServer,
} from './mockServer'
import { PinnedWebSocketTransport } from './pinnedTransport'
import type {
  CaptureRequest,
  ClientMessage,
  Hello,
  Message,
  ServerEvent,
  SurveyEndReason,
} from './types'
import { websocketUrl } from '../config'

export interface PairOptions {
  demo?: boolean
  host?: string
  port?: number
  code?: string
  token?: string
  fingerprint?: string
  sessionToken?: string
  deviceName?: string
}

export interface SessionInfo {
  desktopName: string
  pairingToken?: string
  sessionToken?: string
}

export interface RemoteSession {
  readonly mode: 'mock' | 'network'
  onMessage(handler: (event: ServerEvent) => void): () => void
  connect(options: PairOptions): Promise<SessionInfo>
  disconnect(): void
  send(message: ClientMessage): void
  captureReady(request: CaptureRequest): void
  requestCapture(): void
  nextPoint(): void
  redoPoint(): void
  endSurvey(reason: SurveyEndReason): void
}

export class MockSession implements RemoteSession {
  readonly mode = 'mock' as const
  private readonly server = new MockServer()
  private readySeq = 0

  onMessage(handler: (event: ServerEvent) => void): () => void {
    return this.server.onMessage(handler)
  }

  async connect(options: PairOptions): Promise<SessionInfo> {
    await this.server.connect(options)
    return {
      desktopName: MOCK_DESKTOP_NAME,
      pairingToken: MOCK_PAIRING_TOKEN,
      sessionToken: MOCK_SESSION_TOKEN,
    }
  }

  disconnect(): void {
    this.server.disconnect()
  }

  send(message: ClientMessage): void {
    this.server.send(message)
  }

  captureReady(request: CaptureRequest): void {
    this.readySeq += 1
    this.server.send(captureReadyMessage(`m-ready-${this.readySeq}`, request))
  }

  requestCapture(): void {
    this.server.requestCapture()
  }

  nextPoint(): void {
    this.server.nextPoint()
  }

  redoPoint(): void {
    this.server.redoPoint()
  }

  endSurvey(reason: SurveyEndReason): void {
    this.server.endSurvey(reason)
  }
}

type TransportFactory = (url: string, fingerprint: string) => ClientTransport

export class NetworkSession implements RemoteSession {
  readonly mode = 'network' as const
  private client: ProtocolClient | null = null
  private unsubscribe: (() => void) | null = null
  private readonly handlers = new Set<(event: ServerEvent) => void>()
  private host = ''
  private port = 47_931
  private fingerprint = ''
  private pairingToken: string | undefined
  private sessionToken: string | undefined
  private desktopName = ''
  private readySeq = 0

  constructor(
    private readonly transportFactory: TransportFactory = (url, fingerprint) =>
      new PinnedWebSocketTransport(url, fingerprint),
  ) {}

  onMessage(handler: (event: ServerEvent) => void): () => void {
    this.handlers.add(handler)
    return () => this.handlers.delete(handler)
  }

  async connect(options: PairOptions): Promise<SessionInfo> {
    if (options.demo) {
      throw new Error('The demo desktop is only available with the mock transport.')
    }
    const host = (options.host ?? this.host).trim()
    const port = options.port ?? this.port
    const fingerprint = (options.fingerprint ?? this.fingerprint).trim().toLowerCase()
    if (!host) throw new Error('Enter the desktop address from the pairing QR code.')
    if (!/^sha256:[0-9a-f]{64}$/.test(fingerprint)) {
      throw new Error('Enter the desktop certificate pin (sha256:…) shown with the pairing code.')
    }
    const token = options.token ?? this.pairingToken
    const sessionToken = options.sessionToken ?? this.sessionToken
    const deviceName = options.deviceName ?? 'Neutrafi Remote'
    const auth = token
      ? ({ method: 'pairing_token', token, deviceName } as const)
      : options.code
        ? ({ method: 'pairing_code', code: options.code, deviceName } as const)
        : sessionToken
          ? ({ method: 'session_token', token: sessionToken } as const)
          : null
    if (!auth) {
      throw new Error('Enter the six-digit pairing code, or scan the pairing QR code.')
    }

    this.disconnect()
    const transport = this.transportFactory(websocketUrl(host, port), fingerprint)
    const client = new ProtocolClient(transport, 15_000)
    this.client = client
    this.unsubscribe = client.onEvent((event) => {
      for (const handler of this.handlers) handler(event)
    })

    const hello: Hello = {
      clientName: deviceName.slice(0, 64),
      clientVersion: '1.0.0',
      platform: Platform.OS === 'ios' ? 'ios' : Platform.OS === 'android' ? 'android' : 'other',
      capabilities: ['control', 'survey_mic'],
    }
    const authOk = await client.connect(hello, auth)
    this.host = host
    this.port = port
    this.fingerprint = fingerprint
    this.desktopName = authOk.desktop.name
    if (authOk.pairingToken) this.pairingToken = authOk.pairingToken
    this.sessionToken = authOk.sessionToken
    return {
      desktopName: authOk.desktop.name,
      pairingToken: authOk.pairingToken ?? this.pairingToken,
      sessionToken: authOk.sessionToken,
    }
  }

  disconnect(): void {
    this.unsubscribe?.()
    this.unsubscribe = null
    this.client?.close()
    this.client = null
  }

  send(message: ClientMessage): void {
    if (!this.client) throw new Error('The desktop connection is not open.')
    this.client.sendRaw(message)
  }

  captureReady(request: CaptureRequest): void {
    if (!this.client) throw new Error('The desktop connection is not open.')
    this.readySeq += 1
    this.client.sendRaw(captureReadyMessage(`m-ready-${this.readySeq}`, request))
  }

  requestCapture(): void {
    // The desktop owns capture timing on the real transport.
  }

  nextPoint(): void {
    // The desktop owns point progression on the real transport.
  }

  redoPoint(): void {
    // The desktop owns point progression on the real transport.
  }

  endSurvey(_reason: SurveyEndReason): void {
    // `survey_ended` is a server event; the phone has no leave message in v1.
  }

  /** Last known desktop name, for diagnostics and the paired card. */
  get connectedDesktopName(): string {
    return this.desktopName
  }
}

/** Create the session selected by `EXPO_PUBLIC_NEUTRAFI_TRANSPORT`. */
export function createSession(): RemoteSession {
  return TRANSPORT_MODE === 'pinned' ? new NetworkSession() : new MockSession()
}

/** Serialize a client message for a transport test or a diagnostic log. */
export function encodeClientMessage(message: Message): string {
  return encodeMessage(message)
}
