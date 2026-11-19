import { NetworkSession } from '../session'
import type { ClientTransport } from '../client'
import { encodeMessage, makeMessage, parseMessage } from '../messages'
import type { Message } from '../types'

class FakeTransport implements ClientTransport {
  sent: Message[] = []
  opened = false
  closed = false
  private messageHandlers = new Set<(text: string) => void>()
  private closeHandlers = new Set<(reason: string) => void>()

  async open(): Promise<void> {
    this.opened = true
  }

  send(text: string): void {
    const message = parseMessage(text)
    this.sent.push(message)
    if (message.type === 'hello') {
      this.deliver(
        makeMessage('s-1', 'hello_ack', {
          serverName: 'Studio Mac',
          desktopName: 'Studio Mac',
          protocolVersion: 1,
          authMethods: ['pairing_token', 'pairing_code', 'session_token'],
          capabilities: ['control', 'survey_mic'],
        }),
      )
    } else if (message.type === 'auth') {
      this.deliver(
        makeMessage('s-2', 'auth_ok', {
          sessionToken: 'st_mock_session_token_0000000000000000',
          pairingToken: 'pt_mock_pairing_token_0000000000000000',
          expiresInSec: 600,
          desktop: { name: 'Studio Mac', appVersion: '2.4.0' },
          capabilities: ['control', 'survey_mic'],
        }),
      )
    } else if (message.type === 'survey_join') {
      this.deliver(
        makeMessage('s-3', 'ack', {
          replyTo: message.id,
          requestType: 'survey_join',
          ok: true,
        }),
      )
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

const VALID_PIN = `sha256:${'a'.repeat(64)}`

describe('NetworkSession', () => {
  test('requires a certificate pin before opening a socket', async () => {
    const session = new NetworkSession(() => new FakeTransport())
    await expect(
      session.connect({ code: '428137', host: '192.168.1.24', fingerprint: 'sha256:nope' }),
    ).rejects.toThrow(/certificate pin/)
  })

  test('authenticates with a pairing code and forwards events', async () => {
    const transport = new FakeTransport()
    const session = new NetworkSession(() => transport)
    const events: string[] = []
    session.onMessage((event) => events.push(event.type))

    const info = await session.connect({
      code: '428137',
      host: '192.168.1.24',
      fingerprint: VALID_PIN,
    })
    expect(info.desktopName).toBe('Studio Mac')
    expect(info.pairingToken).toBe('pt_mock_pairing_token_0000000000000000')
    expect(transport.sent.map((message) => message.type)).toEqual(['hello', 'auth'])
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
        correctionEnabled: true,
        bypassed: false,
        profiles: [],
        headroomDb: 4.5,
      }),
    )
    expect(events).toContain('state')
    session.disconnect()
    expect(transport.closed).toBe(true)
  })

  test('sends capture_ready through the transport before upload', async () => {
    const transport = new FakeTransport()
    const session = new NetworkSession(() => transport)
    await session.connect({
      code: '428137',
      host: '192.168.1.24',
      fingerprint: VALID_PIN,
    })
    session.captureReady({
      surveyId: 'srv_room01',
      pointId: 'pt_003',
      durationMs: 7000,
      sampleRateHz: 48000,
      channels: 1,
      encoding: 'f32le',
      maxChunkBytes: 65536,
    })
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
})
