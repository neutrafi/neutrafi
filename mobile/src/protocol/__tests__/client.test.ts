import { ProtocolClient, type ClientTransport } from '../client'
import { encodeMessage, makeMessage, parseMessage } from '../messages'
import type { Message, ServerEvent } from '../types'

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
    } else if (message.type === 'set_volume') {
      this.deliver(
        makeMessage('s-3', 'ack', {
          replyTo: message.id,
          requestType: 'set_volume',
          ok: true,
        }),
      )
      this.deliver(
        makeMessage('s-4', 'state', {
          seq: 1,
          volume: message.payload.volume,
          mute: false,
          neutrafiEnabled: true,
          plays: 'Studio room',
          bypassed: false,
          profiles: [],
          headroomDb: 4.5,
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

  private deliver(message: Message): void {
    for (const handler of this.messageHandlers) handler(encodeMessage(message))
  }
}

describe('ProtocolClient', () => {
  test('completes hello/auth and forwards state events', async () => {
    const transport = new FakeTransport()
    const client = new ProtocolClient(transport, 500)
    const events: ServerEvent[] = []
    client.onEvent((event) => events.push(event))

    const authOk = await client.connect(
      { clientName: 'Ada', clientVersion: '1.0.0', platform: 'ios', capabilities: ['control'] },
      { method: 'pairing_token', token: 'pt_mock_pairing_token_0000000000000000' },
    )
    expect(transport.opened).toBe(true)
    expect(authOk.desktop.name).toBe('Studio Mac')
    expect(transport.sent.map((message) => message.type)).toEqual(['hello', 'auth'])

    await client.sendCommand('set_volume', { volume: 72.5 })
    expect(events.map((event) => event.type)).toEqual(['hello_ack', 'auth_ok', 'ack', 'state'])
    expect(events[1]).toMatchObject({
      type: 'auth_ok',
      payload: { desktop: { name: 'Studio Mac' } },
    })
    expect(events[3]).toMatchObject({ type: 'state', payload: { volume: 72.5 } })
    client.close()
    expect(transport.closed).toBe(true)
  })
})
