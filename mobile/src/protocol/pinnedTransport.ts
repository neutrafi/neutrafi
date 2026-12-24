/**
 * `ClientTransport` backed by the native pinned-WebSocket module.
 *
 * The pin is required before construction. The native side verifies the
 * DER-encoded leaf certificate SHA-256 before `connect` resolves, so the
 * protocol handshake can never run over an unpinned socket (§12.2).
 */
import type { ClientTransport } from './client'
import {
  addPinnedListener,
  closePinnedSocket,
  connectPinnedSocket,
  isMicStreamAvailable,
  isNativeTransportAvailable,
  sendPinnedSocket,
  startPinnedMicStream,
  stopPinnedMicStream,
  type PinnedCloseEvent,
  type PinnedMessageEvent,
  type PinnedMicStreamEndEvent,
} from './native'

let nextConnection = 0

export class PinnedWebSocketTransport implements ClientTransport {
  private readonly id: string
  private readonly messageHandlers = new Set<(text: string) => void>()
  private readonly closeHandlers = new Set<(reason: string) => void>()
  private readonly unsubscribers: Array<() => void> = []
  private closed = false

  constructor(
    readonly url: string,
    readonly pinnedFingerprint: string,
  ) {
    if (!/^sha256:[0-9a-f]{64}$/.test(pinnedFingerprint)) {
      throw new Error('A pinned certificate fingerprint is required.')
    }
    if (!isNativeTransportAvailable()) {
      throw new Error('The pinned transport is not in this build. Use an Expo development build.')
    }
    nextConnection += 1
    this.id = `pc-${Date.now().toString(36)}-${nextConnection}`
  }

  async open(): Promise<void> {
    this.unsubscribers.push(
      addPinnedListener<PinnedMessageEvent>('onMessage', (event) => {
        if (event.id !== this.id) return
        for (const handler of this.messageHandlers) handler(event.data)
      }),
    )
    this.unsubscribers.push(
      addPinnedListener<PinnedCloseEvent>('onClose', (event) => {
        if (event.id !== this.id || this.closed) return
        this.closed = true
        for (const handler of this.closeHandlers) handler(event.reason ?? 'closed')
      }),
    )
    await connectPinnedSocket(this.id, this.url, this.pinnedFingerprint)
  }

  send(text: string): void {
    if (this.closed) throw new Error('The local socket is not open.')
    sendPinnedSocket(this.id, text)
  }

  close(): void {
    if (!this.closed) stopPinnedMicStream(this.id)
    this.closed = true
    // Also after the socket ended by itself: the native side keeps it until it is closed.
    closePinnedSocket(this.id)
    for (const unsubscribe of this.unsubscribers.splice(0)) unsubscribe()
  }

  canStreamMic(): boolean {
    return isMicStreamAvailable()
  }

  async startMicStream(streamNo: number, frameSamples: number, maxSeconds: number): Promise<void> {
    if (this.closed) throw new Error('The local socket is not open.')
    await startPinnedMicStream(this.id, streamNo, frameSamples, maxSeconds)
  }

  stopMicStream(): void {
    stopPinnedMicStream(this.id)
  }

  onMicStreamEnd(handler: (streamNo: number, reason: string) => void): () => void {
    return addPinnedListener<PinnedMicStreamEndEvent>('onMicStreamEnd', (event) => {
      if (event.id === this.id) handler(event.streamNo, event.reason)
    })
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
