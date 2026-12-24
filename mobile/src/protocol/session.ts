/**
 * The app-facing session seam: MockServer for Expo Go/tests, or a real
 * pinned-TLS NFRP client for a development build.
 *
 * Screens only see `RemoteSession`, so switching transport does not change the
 * control or survey flow. The network implementation uses `ProtocolClient`
 * over `PinnedWebSocketTransport`; the certificate pin is mandatory.
 */
import { Platform } from 'react-native'

import { APP_VERSION, REAL_TRANSPORT_AVAILABLE, websocketUrl } from '../config'
import { ProtocolClient, type ClientTransport } from './client'
import { makeMessage } from './messages'
import { MOCK_DESKTOP_NAME, MOCK_PAIRING_TOKEN, MOCK_SESSION_TOKEN, MockServer } from './mockServer'
import { randomNonce } from './native'
import { PinnedWebSocketTransport } from './pinnedTransport'
import { phoneName } from './deviceName'
import { assertLocalHost } from './pairing'
import type {
  AckMessage,
  AuthOk,
  Capability,
  ClientMessage,
  ErrorMessage,
  Hello,
  MicStreamRequestMessage,
  MicStreamStop,
  ServerEvent,
  SurveyEndReason,
} from './types'

export interface PairOptions {
  demo?: boolean
  host?: string
  port?: number
  code?: string
  /** A code needs it: show the number, and say whether the computer shows the same one (§6.1). */
  confirmNumber?: (number: string) => Promise<boolean>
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
  /** Unexpected socket close; intentional disconnect does not call this. */
  onClose(handler: (reason: string) => void): () => void
  connect(options: PairOptions): Promise<SessionInfo>
  disconnect(): void
  /** Ask the desktop to forget this phone when connected; best effort. */
  forget(): Promise<void>
  send(message: ClientMessage): void
  /** Send the redacted phone log; resolves once the desktop acknowledges it (v1.6). */
  sendPhoneLog(text: string): Promise<void>
  requestCapture(): void
  nextPoint(): void
  redoPoint(): void
  endSurvey(reason: SurveyEndReason): void
  /** The phone's mic stream stopped by itself with an error; the desktop is already told. */
  onMicStreamFailed(handler: () => void): () => void
  /** End the open mic stream as failed; false when none is open. */
  interruptMicStream(): boolean
}

export class MockSession implements RemoteSession {
  readonly mode = 'mock' as const
  private readonly server = new MockServer()

  onMessage(handler: (event: ServerEvent) => void): () => void {
    return this.server.onMessage(handler)
  }

  onClose(_handler: (reason: string) => void): () => void {
    return () => undefined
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

  async forget(): Promise<void> {
    // The demo desktop has no paired-device row.
  }

  send(message: ClientMessage): void {
    this.server.send(message)
  }

  async sendPhoneLog(): Promise<void> {
    throw new Error('The demo desktop does not keep phone logs.')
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

  onMicStreamFailed(_handler: () => void): () => void {
    return () => undefined
  }

  interruptMicStream(): boolean {
    return false
  }
}

/** Survey messages the desktop may still send before it reads a `survey_leave`. */
const SURVEY_EVENTS: ReadonlySet<ServerEvent['type']> = new Set<ServerEvent['type']>([
  'position_guidance',
  'position_update',
  'capture_request',
  'capture_result',
  'survey_ended',
  'remote_view',
  'mic_stream_request',
])

type TransportFactory = (url: string, fingerprint: string) => ClientTransport

export class NetworkSession implements RemoteSession {
  readonly mode = 'network' as const
  private client: ProtocolClient | null = null
  private unsubscribe: (() => void) | null = null
  private readonly handlers = new Set<(event: ServerEvent) => void>()
  private readonly closeHandlers = new Set<(reason: string) => void>()
  private host = ''
  private readonly micFailedHandlers = new Set<() => void>()
  private port = 47_931
  private fingerprint = ''
  private pairingToken: string | undefined
  private sessionToken: string | undefined
  private desktopName = ''
  private transport: ClientTransport | null = null
  private stream: { surveyId: string; streamNo: number } | null = null
  private streamSeq = 0
  private leaveSeq = 0
  /** Id of the `survey_leave` the desktop has not answered yet. */
  private leaving: string | null = null
  /**
   * Id of the `survey_join` this phone sent, and the survey the desktop's first
   * guidance then named; null when the phone is in no survey. Only that survey
   * may open the microphone (§7.2).
   */
  private join: { id: string; surveyId?: string } | null = null
  private streamUnsubscribe: (() => void) | null = null
  private closeUnsubscribe: (() => void) | null = null

  constructor(
    private readonly transportFactory: TransportFactory = (url, fingerprint) =>
      new PinnedWebSocketTransport(url, fingerprint),
    private readonly makeNonce: () => string = randomNonce,
  ) {}

  onMessage(handler: (event: ServerEvent) => void): () => void {
    this.handlers.add(handler)
    return () => this.handlers.delete(handler)
  }

  onClose(handler: (reason: string) => void): () => void {
    this.closeHandlers.add(handler)
    return () => this.closeHandlers.delete(handler)
  }

  async connect(options: PairOptions): Promise<SessionInfo> {
    if (options.demo) {
      throw new Error('The demo desktop is only available with the mock transport.')
    }
    const host = (options.host ?? this.host).trim()
    const port = options.port ?? this.port
    const fingerprint = (options.fingerprint ?? this.fingerprint).trim().toLowerCase()
    if (!host) throw new Error('Enter the desktop address from the pairing QR code.')
    assertLocalHost(host)
    if (!/^sha256:[0-9a-f]{64}$/.test(fingerprint)) {
      throw new Error('Enter the desktop certificate pin (sha256:…) shown with the pairing code.')
    }
    // A typed code pairs with the desktop on screen; a kept token may be another desktop's.
    const token = options.token ?? (options.code ? undefined : this.pairingToken)
    const sessionToken = options.sessionToken ?? this.sessionToken
    const deviceName = (options.deviceName ?? phoneName()).slice(0, 64)
    const { code, confirmNumber } = options
    const signIn: ((client: ProtocolClient, hello: Hello) => Promise<AuthOk>) | null = token
      ? (client, hello) => client.connect(hello, { method: 'pairing_token', token, deviceName })
      : code && confirmNumber
        ? (client, hello) =>
            // The native side let no other certificate through, so the pin is the connection's.
            client.connectWithCode(hello, code, {
              pin: fingerprint,
              makeNonce: this.makeNonce,
              confirmNumber,
            })
        : !code && sessionToken
          ? (client, hello) =>
              client.connect(hello, { method: 'session_token', token: sessionToken })
          : null
    if (!signIn) {
      throw new Error('Enter the six-digit pairing code, or scan the pairing QR code.')
    }

    this.disconnect()
    const transport = this.transportFactory(websocketUrl(host, port), fingerprint)
    const client = new ProtocolClient(transport, 15_000)
    this.client = client
    this.transport = transport
    this.leaving = null
    this.unsubscribe = client.onEvent((event) => {
      if (this.leaving && this.isFromLeftSurvey(event)) return
      this.followJoin(event)
      if (event.type === 'capture_request' && !this.hasJoined(event.payload.surveyId)) return
      if (event.type === 'mic_stream_request') void this.startMicStream(event)
      else if (event.type === 'mic_stream_stop') this.stopMicStream(event.payload)
      for (const handler of this.handlers) handler(event)
    })
    this.closeUnsubscribe = client.onClose((reason) => this.handleClosed(client, reason))
    this.streamUnsubscribe =
      transport.onMicStreamEnd?.((streamNo, reason) => this.micStreamEnded(streamNo, reason)) ??
      null

    const capabilities: Capability[] = [
      'control',
      'survey_mic',
      'remote_actions',
      'switch_output',
      'phone_log',
    ]
    if (transport.canStreamMic?.()) capabilities.push('mic_stream')
    const hello: Hello = {
      clientName: deviceName.slice(0, 64),
      clientVersion: APP_VERSION,
      platform: Platform.OS === 'ios' ? 'ios' : Platform.OS === 'android' ? 'android' : 'other',
      capabilities,
    }
    let authOk
    try {
      authOk = await signIn(client, hello)
    } catch (error) {
      if (this.client === client) this.disconnect()
      throw error
    }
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
    this.transport?.stopMicStream?.()
    this.stream = null
    this.join = null
    this.streamUnsubscribe?.()
    this.streamUnsubscribe = null
    this.closeUnsubscribe?.()
    this.closeUnsubscribe = null
    this.unsubscribe?.()
    this.unsubscribe = null
    this.client?.close()
    this.client = null
    this.transport = null
  }

  private handleClosed(client: ProtocolClient, reason: string): void {
    if (this.client !== client) return
    const transport = this.transport
    this.transport?.stopMicStream?.()
    this.stream = null
    this.join = null
    this.client = null
    this.transport = null
    this.streamUnsubscribe?.()
    this.streamUnsubscribe = null
    this.closeUnsubscribe?.()
    this.closeUnsubscribe = null
    this.unsubscribe?.()
    this.unsubscribe = null
    if (transport) {
      try {
        client.close()
      } catch {
        // The socket is already gone.
      }
    }
    for (const handler of this.closeHandlers) handler(reason)
  }

  private sendNow(message: ClientMessage): void {
    const client = this.client
    if (!client) return
    try {
      client.sendRaw(message)
    } catch {
      this.handleClosed(client, 'send failed')
    }
  }

  private replyNow(message: AckMessage | ErrorMessage): void {
    const client = this.client
    if (!client) return
    try {
      client.reply(message)
    } catch {
      this.handleClosed(client, 'send failed')
    }
  }

  async forget(): Promise<void> {
    this.pairingToken = undefined
    this.sessionToken = undefined
    if (!this.client) return
    try {
      await this.client.sendCommand('forget_device', {}, 3_000)
    } catch {
      // An older desktop answers unknown_message and a dead network times out.
      // Either way the phone still clears its own pairing below.
    }
  }

  send(message: ClientMessage): void {
    if (message.type === 'survey_join') this.join = { id: message.id }
    this.sendNow(message)
  }

  async sendPhoneLog(text: string): Promise<void> {
    if (!this.client) throw new Error('Connect to your desktop to send the log.')
    await this.client.sendCommand('phone_log', { text }, 10_000)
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
    this.leaveJoined()
    this.leaveSeq += 1
    this.leaving = `m-leave-${this.leaveSeq}`
    // Best effort: an older desktop answers unknown_message and learns of the
    // leave when the socket closes instead.
    this.sendNow(makeMessage(this.leaving, 'survey_leave', {}))
  }

  /**
   * Messages arrive in order: up to the answer to `survey_leave`, those about a
   * survey are about the one this phone left. They would open its screen, or
   * the microphone, again.
   */
  private isFromLeftSurvey(event: ServerEvent): boolean {
    if (event.type !== 'ack' && event.type !== 'error') return SURVEY_EVENTS.has(event.type)
    if (event.payload.replyTo === this.leaving) this.leaving = null
    return (
      event.type === 'error' && !event.payload.replyTo && event.payload.code === 'capture_rejected'
    )
  }

  /** Learn which survey a join brought this phone into, and when that is over. */
  private followJoin(event: ServerEvent): void {
    if (!this.join) return
    if (event.type === 'position_guidance') this.join.surveyId ??= event.payload.surveyId
    else if (
      event.type === 'survey_ended' ||
      (event.type === 'error' &&
        (event.payload.replyTo === this.join.id || event.payload.code === 'survey_not_active'))
    ) {
      this.leaveJoined()
    }
  }

  private hasJoined(surveyId: string): boolean {
    return this.join?.surveyId === surveyId
  }

  /** The desktop drops the stream with the survey and does not ask to stop it. */
  private leaveJoined(): void {
    this.join = null
    this.closeMicStream()
  }

  /** Answer the desktop's `mic_stream_request` (v1.3): start streaming, then ack. */
  private async startMicStream(message: MicStreamRequestMessage): Promise<void> {
    const client = this.client
    const transport = this.transport
    if (!client || !transport) return
    const request = message.payload
    if (!this.hasJoined(request.surveyId)) {
      this.replyNow(
        makeMessage(this.nextStreamMessageId(), 'error', {
          code: 'survey_not_active',
          message: 'The phone has not joined this survey.',
          retryable: true,
          replyTo: message.id,
        }),
      )
      return
    }
    // Set before the microphone opens, so a stop that arrives meanwhile is seen.
    const stream = { surveyId: request.surveyId, streamNo: request.streamNo }
    this.stream = stream
    try {
      if (!transport.startMicStream || !transport.canStreamMic?.()) {
        throw new Error('This build cannot stream the microphone.')
      }
      await transport.startMicStream(request.streamNo, request.frameSamples, request.maxSeconds)
      if (this.stream !== stream) {
        // A newer stream has replaced this one already; only a stop leaves none.
        if (this.stream === null) transport.stopMicStream?.()
        return
      }
      this.replyNow(
        makeMessage(this.nextStreamMessageId(), 'ack', {
          replyTo: message.id,
          requestType: 'mic_stream_request',
          ok: true,
        }),
      )
    } catch (error) {
      if (this.stream !== stream) return
      this.stream = null
      const denied = (error as { code?: unknown }).code === 'permission_denied'
      this.replyNow(
        makeMessage(this.nextStreamMessageId(), 'error', {
          code: denied ? 'permission_denied' : 'not_available',
          message: denied
            ? 'Microphone permission is off on the phone.'
            : 'The phone could not start streaming the microphone.',
          retryable: !denied,
          replyTo: message.id,
        }),
      )
    }
  }

  private stopMicStream(stop: MicStreamStop): void {
    if (this.stream?.streamNo === stop.streamNo) this.closeMicStream()
  }

  /** Close the microphone if a stream is open or about to open. */
  private closeMicStream(): void {
    if (!this.stream) return
    this.stream = null
    this.transport?.stopMicStream?.()
  }

  /** The native stream ended by itself; the final frame already told the desktop. */
  private micStreamEnded(streamNo: number, reason: string): void {
    const stream = this.stream
    if (!stream || stream.streamNo !== streamNo) return
    this.stream = null
    if (reason !== 'final') {
      this.sendNow(
        makeMessage(this.nextStreamMessageId(), 'mic_stream_stop', {
          surveyId: stream.surveyId,
          streamNo,
          reason: 'failed',
        }),
      )
      for (const handler of this.micFailedHandlers) handler()
    }
  }

  onMicStreamFailed(handler: () => void): () => void {
    this.micFailedHandlers.add(handler)
    return () => this.micFailedHandlers.delete(handler)
  }

  interruptMicStream(): boolean {
    if (!this.stream) return false
    this.transport?.stopMicStream?.()
    this.micStreamEnded(this.stream.streamNo, 'failed')
    return true
  }

  private nextStreamMessageId(): string {
    this.streamSeq += 1
    return `m-stream-${this.streamSeq}`
  }

  /** Last known desktop name, for diagnostics and the paired card. */
  get connectedDesktopName(): string {
    return this.desktopName
  }
}

/** One build can show the demo desktop and connect to a real desktop. */
export class SwitchableSession implements RemoteSession {
  private readonly demo = new MockSession()
  private current: RemoteSession
  private readonly messageHandlers = new Set<(event: ServerEvent) => void>()
  private readonly closeHandlers = new Set<(reason: string) => void>()
  private detachMessage: (() => void) | null = null
  private detachClose: (() => void) | null = null

  constructor(
    private readonly allowNetwork: boolean = REAL_TRANSPORT_AVAILABLE,
    private readonly network: RemoteSession = new NetworkSession(),
  ) {
    this.current = allowNetwork ? network : this.demo
    this.followCurrent()
  }

  get mode(): RemoteSession['mode'] {
    return this.current.mode
  }

  private followCurrent(): void {
    this.detachMessage?.()
    this.detachClose?.()
    this.detachMessage = this.current.onMessage((event) => {
      for (const handler of this.messageHandlers) handler(event)
    })
    this.detachClose = this.current.onClose((reason) => {
      for (const handler of this.closeHandlers) handler(reason)
    })
  }

  private select(next: RemoteSession): void {
    if (next === this.current) return
    const previous = this.current
    previous.disconnect()
    this.current = next
    this.followCurrent()
  }

  onMessage(handler: (event: ServerEvent) => void): () => void {
    this.messageHandlers.add(handler)
    return () => this.messageHandlers.delete(handler)
  }

  onClose(handler: (reason: string) => void): () => void {
    this.closeHandlers.add(handler)
    return () => this.closeHandlers.delete(handler)
  }

  async connect(options: PairOptions): Promise<SessionInfo> {
    if (options.demo) {
      this.select(this.demo)
      return this.demo.connect(options)
    }
    if (!this.allowNetwork) {
      throw new Error(
        'This build can only show the demo desktop. Use a development build of Neutrafi Remote to pair with Neutrafi.',
      )
    }
    this.select(this.network)
    return this.network.connect(options)
  }

  disconnect(): void {
    this.current.disconnect()
  }

  async forget(): Promise<void> {
    if (this.current === this.demo) {
      await this.demo.forget()
      this.demo.disconnect()
      if (this.allowNetwork) this.select(this.network)
      return
    }
    await this.current.forget()
  }

  send(message: ClientMessage): void {
    this.current.send(message)
  }

  sendPhoneLog(text: string): Promise<void> {
    return this.current.sendPhoneLog(text)
  }

  requestCapture(): void {
    this.current.requestCapture()
  }

  nextPoint(): void {
    this.current.nextPoint()
  }

  redoPoint(): void {
    this.current.redoPoint()
  }

  endSurvey(reason: SurveyEndReason): void {
    this.current.endSurvey(reason)
  }

  onMicStreamFailed(handler: () => void): () => void {
    return this.current.onMicStreamFailed(handler)
  }

  interruptMicStream(): boolean {
    return this.current.interruptMicStream()
  }
}

/** Create the app session: both demo and real desktop when the native module is present. */
export function createSession(): RemoteSession {
  return new SwitchableSession(REAL_TRANSPORT_AVAILABLE)
}
