/**
 * Typed NFRP v1 client over a `ClientTransport`: `PinnedWebSocketTransport` for
 * a real desktop, fakes in the tests.
 *
 * React Native's own WebSocket does not show the peer certificate, so a
 * transport for a real desktop must check the SHA-256 pin itself before it hands
 * over the socket. See docs/protocol/LOCAL_PROTOCOL.md §12.2.
 */
import { checkNumber, commitmentOf, PairingStoppedError, type CodeCheck } from './codePairing'
import { encodeMessage, isServerEvent, makeMessage, parseMessage } from './messages'
import type {
  Ack,
  AckMessage,
  Auth,
  AuthOk,
  ClientMessage,
  ErrorCode,
  ErrorMessage,
  Hello,
  HelloAck,
  Message,
  MessageType,
  ServerEvent,
} from './types'
import { PROTOCOL_VERSION } from './types'

export interface ClientTransport {
  open(): Promise<void>
  send(text: string): void
  close(): void
  onMessage(handler: (text: string) => void): () => void
  onClose(handler: (reason: string) => void): () => void
  /** Whether `startMicStream` can stream the mic on this socket (v1.3). */
  canStreamMic?(): boolean
  /** Stream the mic as OVS1 binary frames on this socket (v1.3). */
  startMicStream?(streamNo: number, frameSamples: number, maxSeconds: number): Promise<void>
  stopMicStream?(): void
  /** The stream ended by itself: `final` after maxSeconds, or `failed`. */
  onMicStreamEnd?(handler: (streamNo: number, reason: string) => void): () => void
}

/** No reply arrived in time; the message names the request for the phone log. */
export class RequestTimeoutError extends Error {
  constructor(type: MessageType) {
    super(`Timed out waiting for ${type}.`)
    this.name = 'RequestTimeoutError'
  }
}

export class RemoteProtocolError extends Error {
  constructor(
    readonly code: ErrorCode,
    message: string,
  ) {
    super(message)
    this.name = 'RemoteProtocolError'
  }
}

/** Whether an error code explicitly refuses the phone's pairing token. */
export function isPairingRefusedCode(code: unknown): boolean {
  return code === 'pairing_invalid' || code === 'pairing_expired'
}

/** Only an explicit refusal of the token can mean the desktop forgot us. */
export function isPairingRefused(error: unknown): boolean {
  const code =
    error instanceof RemoteProtocolError
      ? error.code
      : error !== null && typeof error === 'object'
        ? (error as { code?: unknown }).code
        : undefined
  return isPairingRefusedCode(code)
}

/** An `auth` that the desktop answers with `auth_ok` at once: all but the typed code. */
export type TokenAuth = Auth & { method: 'pairing_token' | 'session_token' }

/** The desktop ends its question after 60 s and says so (§6.1); this is for one that says nothing. */
const QUESTION_MS = 65_000

/** The message that answers a request, when it is not `ack`. */
const REPLY_TYPES: Partial<Record<MessageType, MessageType>> = {
  hello: 'hello_ack',
  auth: 'auth_ok',
  pairing_nonce: 'pairing_reveal',
}

interface Waiter<T> {
  type: MessageType
  requestId: string
  resolve: (value: T) => void
  reject: (error: Error) => void
  timer: ReturnType<typeof setTimeout>
}

export class ProtocolClient {
  private nextId = 0
  private readonly eventHandlers = new Set<(event: ServerEvent) => void>()
  private readonly closeHandlers = new Set<(reason: string) => void>()
  private readonly pendingByType = new Map<MessageType, Waiter<unknown>>()
  private readonly pendingById = new Map<string, Waiter<unknown>>()
  private readonly unsubscribers: Array<() => void> = []
  /** Why the connection is over; nothing can be asked any more. */
  private ended: Error | null = null
  /**
   * Set while a typed code is not confirmed on both sides (§6.1). Until then the
   * app sends no command and hears nothing from the desktop, whose last `auth_ok`
   * and `state` wait here.
   */
  private unconfirmed: Map<MessageType, ServerEvent> | null = null

  constructor(
    private readonly transport: ClientTransport,
    private readonly timeoutMs = 10_000,
  ) {
    this.unsubscribers.push(transport.onMessage((text) => this.receive(text)))
    this.unsubscribers.push(
      transport.onClose((reason) => {
        this.failAll(new Error(`Disconnected: ${reason || 'local socket closed'}`))
        for (const handler of this.closeHandlers) handler(reason)
      }),
    )
  }

  onEvent(handler: (event: ServerEvent) => void): () => void {
    this.eventHandlers.add(handler)
    return () => this.eventHandlers.delete(handler)
  }

  onClose(handler: (reason: string) => void): () => void {
    this.closeHandlers.add(handler)
    return () => this.closeHandlers.delete(handler)
  }

  /** `hello` → `hello_ack` → `auth` → `auth_ok`, with protocol version check. */
  async connect(hello: Hello, auth: TokenAuth): Promise<AuthOk> {
    await this.welcome(hello)
    return this.request<AuthOk>('auth', auth)
  }

  /**
   * Pair with the typed code (§6.1). The order is the protection: this phone
   * sends its nonce only after the desktop is bound to its own, and before it
   * knows that one. The result counts only after `auth_ok` and a yes here.
   */
  async connectWithCode(hello: Hello, code: string, check: CodeCheck): Promise<AuthOk> {
    // First, so that a build without a random source does not use up the code.
    const phoneNonce = check.makeNonce()
    this.unconfirmed = new Map()
    await this.welcome(hello)
    const auth: Auth = { method: 'pairing_code', code, deviceName: hello.clientName }
    const { commitment } = await this.request<{ commitment: string }>(
      'auth',
      auth,
      this.timeoutMs,
      'pairing_commitment',
    )
    const { nonce } = await this.request<{ nonce: string }>('pairing_nonce', { nonce: phoneNonce })
    if (commitmentOf(nonce) !== commitment) throw new PairingStoppedError('commitment_mismatch')

    // The desktop can refuse, or be gone, while the person still compares.
    const signedIn = this.waitFor<AuthOk>('auth', this.newId(), QUESTION_MS, 'auth_ok')
    const answer = check.confirmNumber(checkNumber(check.pin, phoneNonce, nonce))
    const same = await Promise.race([answer, signedIn.then(() => answer)])
    if (!same) throw new PairingStoppedError('numbers_differ')
    if (this.ended) throw this.ended
    this.post(makeMessage(this.newId(), 'pairing_confirm', {}))
    const authOk = await signedIn

    const early = this.unconfirmed
    this.unconfirmed = null
    for (const type of ['auth_ok', 'state'] as const) {
      const event = early.get(type)
      if (event) this.emit(event)
    }
    return authOk
  }

  private async welcome(hello: Hello): Promise<void> {
    await this.transport.open()
    const welcome = await this.request<HelloAck>('hello', hello)
    if (welcome.protocolVersion !== PROTOCOL_VERSION) {
      throw new Error(
        `Desktop speaks protocol ${welcome.protocolVersion}; this app needs ${PROTOCOL_VERSION}.`,
      )
    }
  }

  async sendCommand<K extends ClientMessage['type']>(
    type: K,
    payload: Extract<ClientMessage, { type: K }>['payload'],
    timeoutMs?: number,
  ): Promise<Ack> {
    if (this.unconfirmed) throw new Error('This phone is not paired yet.')
    return this.request<Ack>(type, payload, timeoutMs)
  }

  /** Send a pre-built client message without registering a reply waiter. */
  sendRaw(message: ClientMessage): void {
    if (!this.unconfirmed) this.post(message)
  }

  /** Answer a desktop request, such as `mic_stream_request`, with `ack` or `error`. */
  reply(message: AckMessage | ErrorMessage): void {
    this.transport.send(encodeMessage(message as unknown as Message))
  }

  close(): void {
    for (const unsubscribe of this.unsubscribers) unsubscribe()
    this.transport.close()
    this.failAll(new Error('Client closed.'))
    this.closeHandlers.clear()
  }

  private post(message: ClientMessage): void {
    this.transport.send(encodeMessage(message as unknown as Message))
  }

  private newId(): string {
    return `c-${(this.nextId += 1)}`
  }

  private request<T>(
    type: MessageType,
    payload: unknown,
    timeoutMs = this.timeoutMs,
    replyType = REPLY_TYPES[type],
  ): Promise<T> {
    const id = this.newId()
    return this.waitFor<T>(type, id, timeoutMs, replyType, () =>
      this.transport.send(
        encodeMessage(makeMessage(id, type as ClientMessage['type'], payload as never)),
      ),
    )
  }

  /** Wait for a message of `replyType`, or for the `ack` or `error` to message `id`. */
  private waitFor<T>(
    type: MessageType,
    id: string,
    timeoutMs: number,
    replyType?: MessageType,
    send?: () => void,
  ): Promise<T> {
    return new Promise<T>((resolve, reject) => {
      if (this.ended) {
        reject(this.ended)
        return
      }
      const waiter: Waiter<unknown> = {
        type,
        requestId: id,
        resolve: resolve as (value: unknown) => void,
        reject,
        timer: setTimeout(() => {
          this.clearWaiter(waiter)
          reject(new RequestTimeoutError(type))
        }, timeoutMs),
      }
      this.pendingById.set(id, waiter)
      if (replyType) this.pendingByType.set(replyType, waiter)
      send?.()
    })
  }

  private clearWaiter(waiter: Waiter<unknown>): void {
    clearTimeout(waiter.timer)
    this.pendingById.delete(waiter.requestId)
    for (const [key, value] of this.pendingByType) {
      if (value === waiter) this.pendingByType.delete(key)
    }
  }

  private receive(text: string): void {
    let message
    try {
      message = parseMessage(text)
    } catch {
      return
    }
    const typeWaiter = this.pendingByType.get(message.type)
    if (typeWaiter) {
      this.clearWaiter(typeWaiter)
      typeWaiter.resolve(message.payload)
      // Fall through: listeners read capabilities and the resume hint from auth_ok, as the demo sends it.
    }
    if (message.type === 'ack' || message.type === 'error') {
      const replyTo = message.payload.replyTo
      if (replyTo) {
        const waiter = this.pendingById.get(replyTo)
        if (waiter) {
          this.clearWaiter(waiter)
          if (message.type === 'error')
            waiter.reject(new RemoteProtocolError(message.payload.code, message.payload.message))
          else waiter.resolve(message.payload)
        }
      }
    }
    if (!isServerEvent(message)) return
    if (!this.unconfirmed) this.emit(message)
    else if (message.type === 'auth_ok' || message.type === 'state')
      this.unconfirmed.set(message.type, message)
    // Every error of the desktop ends the pairing, whichever step it answers.
    else if (message.type === 'error')
      this.failAll(new RemoteProtocolError(message.payload.code, message.payload.message))
  }

  private emit(event: ServerEvent): void {
    for (const handler of this.eventHandlers) handler(event)
  }

  private failAll(error: Error): void {
    this.ended ??= error
    for (const waiter of [...this.pendingByType.values(), ...this.pendingById.values()]) {
      clearTimeout(waiter.timer)
      waiter.reject(error)
    }
    this.pendingByType.clear()
    this.pendingById.clear()
  }
}
