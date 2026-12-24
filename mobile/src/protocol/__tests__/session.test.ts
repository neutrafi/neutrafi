import { NetworkSession, SwitchableSession } from '../session'
import type { ClientTransport } from '../client'
import { isPairingRefused, RemoteProtocolError } from '../client'
import { captureReadyMessage, encodeMessage, makeMessage, parseMessage } from '../messages'
import type { Message } from '../types'
import { codeStep, PHONE_NONCE } from './codeDesktop'

class FakeTransport implements ClientTransport {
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

class StreamingTransport extends FakeTransport {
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

function streamRequest(id: string, streamNo: number): Message {
  return makeMessage(id, 'mic_stream_request', {
    surveyId: 'srv_1',
    streamNo,
    purpose: 'locate',
    sampleRateHz: 48000,
    encoding: 'f32le',
    frameSamples: 960,
    maxSeconds: 120,
  })
}

const flush = () => new Promise((resolve) => setTimeout(resolve, 0))

const VALID_PIN = `sha256:${'a'.repeat(64)}`
/** The phone was paired before. */
const paired = {
  token: 'pt_mock_pairing_token_0000000000000000',
  host: '192.168.1.24',
  fingerprint: VALID_PIN,
}
/** The phone pairs with the typed code, and its person sees the same number. */
const withCode = {
  code: '428137',
  host: '192.168.1.24',
  fingerprint: VALID_PIN,
  confirmNumber: async () => true,
}

describe('NetworkSession', () => {
  test('requires a certificate pin before opening a socket', async () => {
    const session = new NetworkSession(() => new FakeTransport())
    await expect(
      session.connect({ code: '428137', host: '192.168.1.24', fingerprint: 'sha256:nope' }),
    ).rejects.toThrow(/certificate pin/)
  })

  test('authenticates with a pairing code and forwards events', async () => {
    const transport = new FakeTransport()
    const session = new NetworkSession(
      () => transport,
      () => PHONE_NONCE,
    )
    const events: string[] = []
    session.onMessage((event) => events.push(event.type))

    const info = await session.connect(withCode)
    expect(info.desktopName).toBe('Studio Mac')
    expect(info.pairingToken).toBe('pt_mock_pairing_token_0000000000000000')
    expect(transport.sent.map((message) => message.type)).toEqual([
      'hello',
      'auth',
      'pairing_nonce',
      'pairing_confirm',
    ])
    expect(transport.sent[1]).toMatchObject({
      payload: { method: 'pairing_code', code: '428137' },
    })

    session.send(makeMessage('m-1', 'survey_join', { role: 'phone_mic' }))
    expect(transport.sent.at(-1)).toMatchObject({ type: 'survey_join', id: 'm-1' })

    transport.deliver(
      makeMessage('s-4', 'state', {
        seq: 1,
        volume: 68,
        mute: false,
        neutrafiEnabled: true,
        plays: 'Studio room',
        bypassed: false,
        profiles: [],
        headroomDb: 4.5,
      }),
    )
    expect(events).toContain('state')
    session.disconnect()
    expect(transport.closed).toBe(true)
  })

  test('rejects a host outside the local network before opening a socket', async () => {
    const transport = new FakeTransport()
    const session = new NetworkSession(() => transport)
    for (const host of ['8.8.8.8', '10.0.0.1.example.com', '010.0.0.1', '::ffff:127.0.0.1']) {
      await expect(
        session.connect({ code: '428137', host, fingerprint: VALID_PIN }),
      ).rejects.toThrow(/local network/)
    }
    expect(transport.opened).toBe(false)
  })

  test('sends capture_ready through the transport before upload', async () => {
    const transport = new FakeTransport()
    const session = new NetworkSession(() => transport)
    await session.connect(paired)
    session.send(captureReadyMessage('m-1', { surveyId: 'srv_room01', pointId: 'pt_003' }))
    const sent = transport.sent.at(-1)
    expect(sent).toMatchObject({
      type: 'capture_ready',
      payload: {
        surveyId: 'srv_room01',
        pointId: 'pt_003',
      },
    })
    if (sent?.type !== 'capture_ready') throw new Error('expected capture_ready')
    expect(sent.payload.capturedAtMs).toEqual(expect.any(Number))
  })

  test('uses the short-lived session token when no code is supplied', async () => {
    const transport = new FakeTransport()
    const session = new NetworkSession(() => transport)
    await session.connect({
      sessionToken: 'st_mock_session_token_0000000000000000',
      host: 'studio.local',
      fingerprint: VALID_PIN,
    })
    expect(transport.sent[1]).toMatchObject({
      payload: { method: 'session_token', token: 'st_mock_session_token_0000000000000000' },
    })
  })

  test('an explicit refusal of the token is a pairing refusal, a network error is not', async () => {
    const transport = new FakeTransport()
    transport.authError = { code: 'pairing_invalid', message: 'This phone is forgotten.' }
    const session = new NetworkSession(
      () => transport,
      () => PHONE_NONCE,
    )
    const error = await session.connect(withCode).catch((value: unknown) => value)
    expect(error).toBeInstanceOf(RemoteProtocolError)
    expect((error as RemoteProtocolError).code).toBe('pairing_invalid')
    expect(isPairingRefused(error)).toBe(true)
    expect(isPairingRefused(new Error('Could not reach the desktop.'))).toBe(false)
  })

  test('forget asks a connected desktop to remove this phone', async () => {
    const transport = new FakeTransport()
    const session = new NetworkSession(() => transport)
    await session.connect(paired)
    await session.forget()
    expect(transport.sent.at(-1)).toMatchObject({ type: 'forget_device', payload: {} })
    session.disconnect()
  })

  test('leaves the survey on the desktop without closing the control socket', async () => {
    const transport = new FakeTransport()
    const session = new NetworkSession(() => transport)
    await session.connect(paired)
    session.endSurvey('desktop_ended')
    expect(transport.sent.at(-1)).toMatchObject({ type: 'survey_leave', payload: {} })
    expect(transport.closed).toBe(false)
    session.disconnect()
  })

  test('forget still clears the phone when an older desktop answers unknown_message', async () => {
    const transport = new FakeTransport()
    transport.forgetError = { code: 'unknown_message', message: 'Unknown message.' }
    const session = new NetworkSession(() => transport)
    await session.connect(paired)
    await expect(session.forget()).resolves.toBeUndefined()
    expect(transport.sent.at(-1)).toMatchObject({ type: 'forget_device' })
    session.disconnect()
  })
})

describe('NetworkSession stored tokens', () => {
  test('a typed code is used even when an earlier desktop gave this phone a token', async () => {
    const transports: FakeTransport[] = []
    const session = new NetworkSession(
      () => {
        const transport = new FakeTransport()
        transports.push(transport)
        return transport
      },
      () => PHONE_NONCE,
    )
    await session.connect(withCode)
    await session.connect({ ...withCode, code: '901234', host: '192.168.1.60' })
    expect(transports[1].sent[1]).toMatchObject({
      payload: { method: 'pairing_code', code: '901234' },
    })
    session.disconnect()
  })

  test('forget drops the tokens this phone held for the desktop', async () => {
    const session = new NetworkSession(() => new FakeTransport())
    await session.connect(paired)
    await session.forget()
    await expect(session.connect({ host: '192.168.1.24', fingerprint: VALID_PIN })).rejects.toThrow(
      /six-digit pairing code/,
    )
  })
})

describe('SwitchableSession', () => {
  test('shows the demo and leaves it for a real desktop or Forget', async () => {
    const transport = new FakeTransport()
    const network = new NetworkSession(
      () => transport,
      () => PHONE_NONCE,
    )
    const session = new SwitchableSession(true, network)
    const events: string[] = []
    session.onMessage((event) => events.push(event.type))

    await session.connect({ demo: true })
    expect(session.mode).toBe('mock')
    expect(events).toContain('auth_ok')
    expect(events).toContain('state')
    expect(transport.opened).toBe(false)

    await session.connect(withCode)
    expect(session.mode).toBe('network')
    expect(transport.opened).toBe(true)
    expect(transport.sent.at(-1)?.type).toBe('pairing_confirm')

    session.disconnect()
  })

  test('Forget in the demo leaves the demo mode in a real build', async () => {
    const session = new SwitchableSession(true, new NetworkSession(() => new FakeTransport()))
    await session.connect({ demo: true })
    expect(session.mode).toBe('mock')
    await session.forget()
    expect(session.mode).toBe('network')
  })

  test('a demo-only build refuses a real pairing but runs the demo', async () => {
    const transport = new FakeTransport()
    const session = new SwitchableSession(false, new NetworkSession(() => transport))
    await expect(
      session.connect({ code: '428137', host: '192.168.1.24', fingerprint: VALID_PIN }),
    ).rejects.toThrow(/can only show the demo desktop/)
    expect(transport.opened).toBe(false)
    await session.connect({ demo: true })
    expect(session.mode).toBe('mock')
  })
})

describe('NetworkSession mic stream', () => {
  test('offers mic_stream, starts on request, acks and stops when the desktop stops', async () => {
    const transport = new StreamingTransport()
    const session = new NetworkSession(() => transport)
    await session.connect(paired)
    expect(transport.sent[0]).toMatchObject({
      type: 'hello',
      payload: {
        capabilities: [
          'control',
          'survey_mic',
          'remote_actions',
          'switch_output',
          'phone_log',
          'mic_stream',
        ],
      },
    })

    transport.deliver(streamRequest('s-10', 3))
    await flush()
    expect(transport.started).toEqual([[3, 960, 120]])
    expect(transport.sent.at(-1)).toMatchObject({
      type: 'ack',
      payload: { replyTo: 's-10', requestType: 'mic_stream_request', ok: true },
    })

    transport.deliver(
      makeMessage('s-11', 'mic_stream_stop', { surveyId: 'srv_1', streamNo: 3, reason: 'stopped' }),
    )
    expect(transport.stopped).toBe(1)
    session.disconnect()
  })

  test('a stop that arrives while the mic is still starting stops it and sends no ack', async () => {
    const transport = new StreamingTransport()
    let started!: () => void
    transport.startMicStream = () => new Promise<void>((resolve) => (started = resolve))
    const session = new NetworkSession(() => transport)
    await session.connect(paired)
    transport.deliver(streamRequest('s-20', 8))
    await flush()
    transport.deliver(
      makeMessage('s-21', 'mic_stream_stop', { surveyId: 'srv_1', streamNo: 8, reason: 'stopped' }),
    )
    const [sent, stopped] = [transport.sent.length, transport.stopped]
    started()
    await flush()
    expect(transport.stopped).toBe(stopped + 1)
    expect(transport.sent).toHaveLength(sent)
    session.disconnect()
  })

  test('closes the mic when this phone leaves the survey or the desktop ends it', async () => {
    const transport = new StreamingTransport()
    const session = new NetworkSession(() => transport)
    await session.connect(paired)
    transport.deliver(streamRequest('s-30', 1))
    await flush()
    session.endSurvey('desktop_ended')
    expect(transport.stopped).toBe(1)

    // Asked for before the desktop heard of the leave.
    transport.deliver(streamRequest('s-30b', 9))
    await flush()
    expect(transport.started).toHaveLength(1)
    transport.deliver(
      makeMessage('s-30c', 'ack', {
        replyTo: transport.sent.at(-1)!.id,
        requestType: 'survey_leave',
        ok: true,
      }),
    )

    transport.deliver(streamRequest('s-31', 2))
    await flush()
    transport.deliver(
      makeMessage('s-32', 'survey_ended', { surveyId: 'srv_1', reason: 'desktop_ended' }),
    )
    expect(transport.stopped).toBe(2)
    session.disconnect()
  })

  test('answers permission_denied when the mic is off', async () => {
    const transport = new StreamingTransport()
    transport.failStart = Object.assign(new Error('denied'), { code: 'permission_denied' })
    const session = new NetworkSession(() => transport)
    await session.connect(paired)
    transport.deliver(streamRequest('s-12', 4))
    await flush()
    expect(transport.sent.at(-1)).toMatchObject({
      type: 'error',
      payload: { code: 'permission_denied', retryable: false, replyTo: 's-12' },
    })
    session.disconnect()
  })

  test('tells the desktop when the native stream fails, but not after the final frame', async () => {
    const transport = new StreamingTransport()
    const session = new NetworkSession(() => transport)
    await session.connect(paired)
    transport.deliver(streamRequest('s-13', 5))
    await flush()
    const failed = jest.fn()
    const unsubscribe = session.onMicStreamFailed(failed)
    transport.end(5, 'failed')
    expect(transport.sent.at(-1)).toMatchObject({
      type: 'mic_stream_stop',
      payload: { surveyId: 'srv_1', streamNo: 5, reason: 'failed' },
    })
    expect(failed).toHaveBeenCalledTimes(1)
    unsubscribe()
    transport.deliver(streamRequest('s-14', 6))
    await flush()
    const count = transport.sent.length
    transport.end(6, 'final')
    expect(transport.sent.length).toBe(count)
    session.disconnect()
  })

  test('ends an open stream as failed when the app cannot record any more', async () => {
    const transport = new StreamingTransport()
    const session = new NetworkSession(() => transport)
    await session.connect(paired)
    expect(session.interruptMicStream()).toBe(false)
    transport.deliver(streamRequest('s-16', 8))
    await flush()
    expect(session.interruptMicStream()).toBe(true)
    expect(transport.stopped).toBe(1)
    expect(transport.sent.at(-1)).toMatchObject({
      type: 'mic_stream_stop',
      payload: { surveyId: 'srv_1', streamNo: 8, reason: 'failed' },
    })
    expect(session.interruptMicStream()).toBe(false)
    session.disconnect()
  })

  test('a build without streaming neither offers it nor accepts a request', async () => {
    const transport = new FakeTransport()
    const session = new NetworkSession(() => transport)
    await session.connect(paired)
    expect(transport.sent[0]).toMatchObject({
      type: 'hello',
      payload: {
        capabilities: ['control', 'survey_mic', 'remote_actions', 'switch_output', 'phone_log'],
      },
    })
    transport.deliver(streamRequest('s-15', 7))
    await flush()
    expect(transport.sent.at(-1)).toMatchObject({
      type: 'error',
      payload: { code: 'not_available', replyTo: 's-15' },
    })
    session.disconnect()
  })
})
