import { NetworkSession } from '../session'
import { makeMessage } from '../messages'
import type { Message } from '../types'
import { StreamingTransport } from './fakeTransport'
import { joinAnswer } from './surveyDesktop'

function captureRequest(id: string, surveyId: string): Message {
  return makeMessage(id, 'capture_request', {
    surveyId,
    pointId: 'pt_001',
    durationMs: 7_000,
    sampleRateHz: 48_000,
    channels: 1,
    encoding: 'f32le',
    maxChunkBytes: 65_536,
  })
}

function streamRequest(id: string, streamNo: number, surveyId = 'srv_1'): Message {
  return makeMessage(id, 'mic_stream_request', {
    surveyId,
    streamNo,
    purpose: 'locate',
    sampleRateHz: 48000,
    encoding: 'f32le',
    frameSamples: 960,
    maxSeconds: 120,
  })
}

/** The person taps Join, and the desktop lets the phone into `srv_1`. */
function joinSurvey(session: NetworkSession, transport: StreamingTransport): void {
  session.send(makeMessage('m-join', 'survey_join', { role: 'phone_mic' }))
  for (const message of joinAnswer(transport.sent)) transport.deliver(message)
}

const flush = () => new Promise((resolve) => setTimeout(resolve, 0))

const paired = {
  token: 'pt_mock_pairing_token_0000000000000000',
  host: '192.168.1.24',
  fingerprint: `sha256:${'a'.repeat(64)}`,
}

describe('the microphone and the survey this phone joined', () => {
  async function connected() {
    const transports: StreamingTransport[] = []
    const session = new NetworkSession(() => {
      transports.push(new StreamingTransport())
      return transports.at(-1)!
    })
    const events: string[] = []
    session.onMessage((event) => events.push(event.type))
    await session.connect(paired)
    /** Ask for a recording and a stream; tell which of them would open the microphone. */
    const ask = async (surveyId = 'srv_1') => {
      const transport = transports.at(-1)!
      const [heard, started] = [events.length, transport.started.length]
      transport.deliver(captureRequest('s-40', surveyId))
      transport.deliver(streamRequest('s-41', 1, surveyId))
      await flush()
      return {
        record: events.slice(heard).includes('capture_request'),
        stream: transport.started.length > started,
        answer: transport.sent.at(-1)!,
      }
    }
    return { session, transports, ask }
  }

  const refused = {
    record: false,
    stream: false,
    answer: {
      type: 'error',
      payload: { code: 'survey_not_active', retryable: true, replyTo: 's-41' },
    },
  }
  const opened = { record: true, stream: true, answer: { type: 'ack' } }

  test('stays closed until the desktop has let this phone join', async () => {
    const { session, transports, ask } = await connected()
    const [transport] = transports
    expect(await ask()).toMatchObject(refused)
    // Guidance that this phone did not ask for is not a join.
    const join = makeMessage('m-join', 'survey_join', { role: 'phone_mic' })
    const [ack, guidance] = joinAnswer([join])
    transport.deliver(guidance)
    expect(await ask()).toMatchObject(refused)

    session.send(join)
    transport.deliver(ack)
    expect(await ask()).toMatchObject(refused)
    transport.deliver(guidance)
    expect(await ask()).toMatchObject(opened)
    session.disconnect()
  })

  test('stays closed for another survey, also when the desktop names it later', async () => {
    const { session, transports, ask } = await connected()
    joinSurvey(session, transports[0])
    expect(await ask('srv_2')).toMatchObject(refused)
    transports[0].deliver(joinAnswer(transports[0].sent, 'srv_2')[1])
    expect(await ask('srv_2')).toMatchObject(refused)
    expect(await ask('srv_1')).toMatchObject(opened)
    session.disconnect()
  })

  test.each<[string, (session: NetworkSession, transport: StreamingTransport) => void]>([
    [
      'the desktop refused the join',
      (_session, transport) =>
        transport.deliver(
          makeMessage('s-43', 'error', {
            code: 'permission_denied',
            message: 'No.',
            retryable: false,
            replyTo: 'm-join',
          }),
        ),
    ],
    [
      'the desktop says that this phone is in no survey',
      (_session, transport) =>
        transport.deliver(
          makeMessage('s-43', 'error', {
            code: 'survey_not_active',
            message: 'No survey.',
            retryable: true,
          }),
        ),
    ],
    [
      'the desktop ended the survey',
      (_session, transport) =>
        transport.deliver(
          makeMessage('s-43', 'survey_ended', { surveyId: 'srv_1', reason: 'completed' }),
        ),
    ],
    [
      'this phone left it',
      (session, transport) => {
        session.endSurvey('desktop_ended')
        transport.deliver(
          makeMessage('s-43', 'ack', {
            replyTo: transport.sent.at(-1)!.id,
            requestType: 'survey_leave',
            ok: true,
          }),
        )
      },
    ],
  ])('is closed, and stays closed, when %s', async (_name, end) => {
    const { session, transports, ask } = await connected()
    joinSurvey(session, transports[0])
    expect(await ask()).toMatchObject(opened)
    end(session, transports[0])
    expect(transports[0].stopped).toBe(1)
    // Guidance that comes late does not bring the phone back in.
    transports[0].deliver(joinAnswer(transports[0].sent)[1])
    expect(await ask()).toMatchObject(refused)
    session.disconnect()
  })

  test('stays closed after a new connection until this phone joins again', async () => {
    const { session, transports, ask } = await connected()
    joinSurvey(session, transports[0])
    await session.connect(paired)
    expect(await ask()).toMatchObject(refused)
    joinSurvey(session, transports[1])
    expect(await ask()).toMatchObject(opened)
    session.disconnect()
  })
})
