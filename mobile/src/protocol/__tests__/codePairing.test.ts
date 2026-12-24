import { readFileSync } from 'fs'
import { join } from 'path'

import type { ClientTransport } from '../client'
import { checkNumber, commitmentOf } from '../codePairing'
import { encodeMessage, makeMessage, parseMessage } from '../messages'
import { NetworkSession } from '../session'
import type { Message } from '../types'

interface Example {
  pin: string
  phoneNonce: string
  desktopNonce: string
  commitment: string
  number: string
}

const examples = readFileSync(
  join(__dirname, '../../../../docs/protocol/examples/pairing_number.jsonl'),
  'utf8',
)
  .trim()
  .split('\n')
  .map((line) => JSON.parse(line) as Example)

/** The one with leading zeros. */
const example = examples[4]

/** Says only what the test makes it say. */
class SilentDesktop implements ClientTransport {
  sent: Message[] = []
  opened = false
  closed = false
  private onText: (text: string) => void = () => undefined
  private onEnd: (reason: string) => void = () => undefined

  async open(): Promise<void> {
    this.opened = true
  }
  send(text: string): void {
    if (this.closed) throw new Error('The local socket is not open.')
    this.sent.push(parseMessage(text))
  }
  close(): void {
    this.closed = true
  }
  onMessage(handler: (text: string) => void): () => void {
    this.onText = handler
    return () => (this.onText = () => undefined)
  }
  onClose(handler: (reason: string) => void): () => void {
    this.onEnd = handler
    return () => (this.onEnd = () => undefined)
  }

  async say(...messages: Message[]): Promise<void> {
    for (const message of messages) this.onText(encodeMessage(message))
    await turns()
  }
  async drop(): Promise<void> {
    this.closed = true
    this.onEnd('network lost')
    await turns()
  }
  get types(): string[] {
    return this.sent.map((message) => message.type)
  }
}

async function turns(): Promise<void> {
  for (let index = 0; index < 10; index += 1) await Promise.resolve()
}

const helloAck = makeMessage('s-1', 'hello_ack', {
  serverName: 'Studio Mac',
  desktopName: 'Studio Mac',
  protocolVersion: 1,
  authMethods: ['pairing_token', 'pairing_code', 'session_token'],
  capabilities: ['control'],
})
const commitment = makeMessage('s-2', 'pairing_commitment', { commitment: example.commitment })
const reveal = makeMessage('s-3', 'pairing_reveal', { nonce: example.desktopNonce })
const signedIn = [
  makeMessage('s-4', 'auth_ok', {
    sessionToken: 'st_mock_session_token_0000000000000000',
    pairingToken: 'pt_mock_pairing_token_0000000000000000',
    expiresInSec: 600,
    desktop: { name: 'Studio Mac', appVersion: '2.4.0' },
    capabilities: ['control'],
  }),
  makeMessage('s-5', 'state', {
    seq: 1,
    volume: 68,
    mute: false,
    neutrafiEnabled: true,
    plays: 'Studio room',
    bypassed: false,
    profiles: [],
    headroomDb: 4.5,
  }),
]

const sessions: NetworkSession[] = []
afterEach(() => {
  for (const session of sessions.splice(0)) session.disconnect()
})

/** A phone that has sent the code; `answer` is what its person says to the number. */
async function phoneWithCode(makeNonce = () => example.phoneNonce) {
  const desktop = new SilentDesktop()
  const session = new NetworkSession(() => desktop, makeNonce)
  sessions.push(session)
  const events: string[] = []
  session.onMessage((event) => events.push(event.type))
  let answer!: (same: boolean) => void
  const shown: string[] = []
  const outcome: { result?: unknown; error?: unknown } = {}
  void session
    .connect({
      code: '428137',
      host: '192.168.1.24',
      fingerprint: example.pin,
      confirmNumber: (number) => {
        shown.push(number)
        return new Promise((resolve) => (answer = resolve))
      },
    })
    .then(
      (result) => (outcome.result = result),
      (error: unknown) => (outcome.error = error),
    )
  await turns()
  await desktop.say(helloAck)
  return {
    desktop,
    events,
    shown,
    outcome,
    answer: async (same: boolean) => {
      answer(same)
      await turns()
    },
  }
}

/** Up to the question on the screen of the phone. */
async function phoneWithNumber() {
  const phone = await phoneWithCode()
  await phone.desktop.say(commitment)
  await phone.desktop.say(reveal)
  expect(phone.shown).toEqual([example.number])
  return phone
}

describe('the check number', () => {
  test.each(examples)('of the shared example $number', (line) => {
    expect(commitmentOf(line.desktopNonce)).toBe(line.commitment)
    expect(checkNumber(line.pin, line.phoneNonce, line.desktopNonce)).toBe(line.number)
  })
})

describe('pairing with the typed code', () => {
  test('sends the nonce only after the desktop is bound to its own', async () => {
    const { desktop, shown } = await phoneWithCode()
    expect(desktop.types).toEqual(['hello', 'auth'])
    // Too early: this phone has not chosen in the open yet.
    await desktop.say(reveal)
    expect(desktop.types).toEqual(['hello', 'auth'])

    await desktop.say(commitment)
    expect(desktop.sent[2]).toMatchObject({
      type: 'pairing_nonce',
      payload: { nonce: example.phoneNonce },
    })
    expect(shown).toEqual([])
    await desktop.say(reveal)
    expect(shown).toEqual(['000463'])
    expect(desktop.types).toEqual(['hello', 'auth', 'pairing_nonce'])
  })

  test('ends when the desktop reveals another nonce than it promised', async () => {
    const { desktop, events, shown, outcome } = await phoneWithCode()
    await desktop.say(commitment)
    await desktop.say(makeMessage('s-3', 'pairing_reveal', { nonce: 'cc'.repeat(32) }))
    expect(outcome.error).toMatchObject({ code: 'commitment_mismatch' })
    expect(shown).toEqual([])
    expect(desktop.closed).toBe(true)
    expect(desktop.types).not.toContain('pairing_confirm')
    expect(events).toEqual([])
  })

  test('is not signed in by auth_ok instead of the check', async () => {
    const { desktop, events, outcome } = await phoneWithCode()
    await desktop.say(...signedIn)
    expect(events).toEqual([])
    expect(outcome).toEqual({})
  })

  test('hears of the desktop after yes and auth_ok only: yes first', async () => {
    const { desktop, events, outcome, answer } = await phoneWithNumber()
    await answer(true)
    await desktop.say(
      makeMessage('s-7', 'mic_stream_request', {
        surveyId: 'srv_1',
        streamNo: 1,
        purpose: 'locate',
        sampleRateHz: 48000,
        encoding: 'f32le',
        frameSamples: 960,
        maxSeconds: 120,
      }),
    )
    // The request for the microphone is not even answered.
    expect(desktop.types.at(-1)).toBe('pairing_confirm')
    expect({ events, outcome }).toEqual({ events: [], outcome: {} })
    await desktop.say(...signedIn)
    expect(events).toEqual(['auth_ok', 'state'])
    expect(outcome.result).toMatchObject({ desktopName: 'Studio Mac' })
  })

  test('hears of the desktop after yes and auth_ok only: auth_ok first', async () => {
    const { desktop, events, outcome, answer } = await phoneWithNumber()
    await desktop.say(...signedIn)
    expect({ events, outcome }).toEqual({ events: [], outcome: {} })
    await answer(true)
    expect(events).toEqual(['auth_ok', 'state'])
    expect(outcome.result).toMatchObject({ desktopName: 'Studio Mac' })
  })

  test('No closes the connection and signs nobody in, also after auth_ok', async () => {
    const { desktop, events, outcome, answer } = await phoneWithNumber()
    await desktop.say(...signedIn)
    await answer(false)
    expect(outcome.error).toMatchObject({ code: 'numbers_differ' })
    expect(desktop.closed).toBe(true)
    expect(desktop.types).not.toContain('pairing_confirm')
    expect(events).toEqual([])
  })

  test('ends while the person compares when the desktop refuses or is gone', async () => {
    const refused = await phoneWithNumber()
    await refused.desktop.say(
      makeMessage('s-6', 'error', {
        code: 'permission_denied',
        message: 'This phone was not allowed on the desktop.',
        retryable: false,
        replyTo: refused.desktop.sent[1].id,
      }),
    )
    expect(refused.outcome.error).toMatchObject({ code: 'permission_denied' })
    expect(refused.events).toEqual([])

    const gone = await phoneWithNumber()
    await gone.desktop.drop()
    expect(gone.outcome.error).toMatchObject({ message: 'Disconnected: network lost' })
  })

  test.each([
    ['is gone', (desktop: SilentDesktop) => desktop.drop()],
    [
      'took its auth_ok back',
      (desktop: SilentDesktop) =>
        desktop.say(
          makeMessage('s-6', 'error', {
            code: 'pairing_invalid',
            message: 'This phone was removed.',
            retryable: false,
          }),
        ),
    ],
  ])('a yes signs nobody in when the desktop %s', async (_name, end) => {
    const { desktop, events, outcome, answer } = await phoneWithNumber()
    await desktop.say(...signedIn)
    await end(desktop)
    await answer(true)
    expect(outcome.result).toBeUndefined()
    expect(outcome.error).toBeDefined()
    expect(events).toEqual([])
  })

  test('waits longer for the people than for a sign-in, but not for ever', async () => {
    jest.useFakeTimers()
    try {
      const { outcome, answer } = await phoneWithNumber()
      await answer(true)
      jest.advanceTimersByTime(60_000)
      await turns()
      expect(outcome).toEqual({})
      jest.advanceTimersByTime(5_000)
      await turns()
      expect(outcome.error).toMatchObject({ name: 'RequestTimeoutError' })
    } finally {
      jest.useRealTimers()
    }
  })

  test('does not use up the code in a build without a random source', async () => {
    const { desktop, outcome } = await phoneWithCode(() => {
      throw new Error('no random source')
    })
    expect(outcome.error).toMatchObject({ message: 'no random source' })
    expect(desktop.opened).toBe(false)
  })
})
