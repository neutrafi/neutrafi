import type { ClientTransport } from '../client'
import { encodeMessage, makeMessage, parseMessage } from '../messages'
import type { Message } from '../types'
import { codeStep } from './codeDesktop'

/** A desktop that answers hello, auth, the check of a typed code, survey_join and forget_device. */
export class FakeTransport implements ClientTransport {
  sent: Message[] = []
  opened = false
  closed = false
  authError: { code: string; message: string } | null = null
  forgetError: { code: string; message: string } | null = null
  private messageHandlers = new Set<(text: string) => void>()
  private closeHandlers = new Set<(reason: string) => void>()

  async open(): Promise<void> {
    this.opened = true
  }

  send(text: string): void {
    const message = parseMessage(text)
    this.sent.push(message)
    const step = this.authError ? null : codeStep(message)
    if (step) {
      this.deliver(step)
    } else if (message.type === 'hello') {
      this.deliver(
        makeMessage('s-1', 'hello_ack', {
          serverName: 'Studio Mac',
          desktopName: 'Studio Mac',
          protocolVersion: 1,
          authMethods: ['pairing_token', 'pairing_code', 'session_token'],
          capabilities: ['control', 'survey_mic'],
        }),
      )
    } else if (message.type === 'auth' || message.type === 'pairing_confirm') {
      if (this.authError) {
        this.deliver(
          makeMessage('s-2', 'error', {
            code: this.authError.code as never,
            message: this.authError.message,
            retryable: false,
            replyTo: message.id,
          }),
        )
      } else {
        this.deliver(
          makeMessage('s-2', 'auth_ok', {
            sessionToken: 'st_mock_session_token_0000000000000000',
            pairingToken: 'pt_mock_pairing_token_0000000000000000',
            expiresInSec: 600,
            desktop: { name: 'Studio Mac', appVersion: '2.4.0' },
            capabilities: ['control', 'survey_mic'],
          }),
        )
      }
    } else if (message.type === 'survey_join') {
      this.deliver(
        makeMessage('s-3', 'ack', {
          replyTo: message.id,
          requestType: 'survey_join',
          ok: true,
        }),
      )
    } else if (message.type === 'forget_device') {
      if (this.forgetError) {
        this.deliver(
          makeMessage('s-4', 'error', {
            code: this.forgetError.code as never,
            message: this.forgetError.message,
            retryable: false,
            replyTo: message.id,
          }),
        )
      } else {
        this.deliver(
          makeMessage('s-4', 'ack', {
            replyTo: message.id,
            requestType: 'forget_device',
            ok: true,
          }),
        )
      }
    }
  }

  close(): void {
    this.closed = true
  }

  onMessage(handler: (text: string) => void): () => void {
    this.messageHandlers.add(handler)
    return () => this.messageHandlers.delete(handler)
  }

  onClose(handler: (reason: string) => void): () => void {
    this.closeHandlers.add(handler)
    return () => this.closeHandlers.delete(handler)
  }

  deliver(message: Message): void {
    for (const handler of this.messageHandlers) handler(encodeMessage(message))
  }
}

/** The same in a build that can stream the microphone. */
export class StreamingTransport extends FakeTransport {
  started: Array<[number, number, number]> = []
  stopped = 0
  failStart: unknown = null
  private endHandler: ((streamNo: number, reason: string) => void) | null = null

  canStreamMic(): boolean {
    return true
  }

  async startMicStream(streamNo: number, frameSamples: number, maxSeconds: number): Promise<void> {
    if (this.failStart) throw this.failStart
    this.started.push([streamNo, frameSamples, maxSeconds])
  }

  stopMicStream(): void {
    this.stopped += 1
  }

  onMicStreamEnd(handler: (streamNo: number, reason: string) => void): () => void {
    this.endHandler = handler
    return () => {
      this.endHandler = null
    }
  }

  end(streamNo: number, reason: string): void {
    this.endHandler?.(streamNo, reason)
  }
}
