import { makeMessage } from '../messages'
import { MockServer } from '../mockServer'
import { demoPcm, pcmChunk } from '../pcm'
import type { CaptureResult, PositionGuidance, ServerEvent, State } from '../types'

function ofType<T extends ServerEvent['type']>(
  events: ServerEvent[],
  type: T,
): Array<Extract<ServerEvent, { type: T }>> {
  return events.filter((event): event is Extract<ServerEvent, { type: T }> => event.type === type)
}

function last<T>(values: T[]): T {
  return values[values.length - 1]
}

describe('MockServer', () => {
  let server: MockServer
  let events: ServerEvent[]

  beforeEach(() => {
    server = new MockServer()
    events = []
    server.onMessage((event) => events.push(event))
  })

  test('completes the handshake and publishes a snapshot', async () => {
    await server.connect({ demo: true })
    expect(events.map((event) => event.type)).toEqual(['hello_ack', 'auth_ok', 'state'])
    const state = last(ofType(events, 'state')).payload
    expect(state.volume).toBe(68)
    expect(state.neutrafiEnabled).toBe(true)
    expect(state.profiles.length).toBeGreaterThan(0)
  })

  test('a typed code asks for the check number before it signs in', async () => {
    const seen: Array<[string, string[]]> = []
    const answer = (same: boolean) => (number: string) => {
      seen.push([number, events.map((event) => event.type)])
      return Promise.resolve(same)
    }
    await expect(
      server.connect({ code: '428137', confirmNumber: answer(false) }),
    ).rejects.toMatchObject({ code: 'numbers_differ' })
    expect(seen).toEqual([[expect.stringMatching(/^[0-9]{6}$/), ['hello_ack']]])
    expect(events.map((event) => event.type)).toEqual(['hello_ack'])

    await server.connect({ code: '428137', confirmNumber: answer(true) })
    expect(events.map((event) => event.type).slice(1)).toEqual(['hello_ack', 'auth_ok', 'state'])
  })

  test('applies volume, mute and main switch commands', async () => {
    await server.connect({ demo: true })
    server.send(makeMessage('c-1', 'set_volume', { volume: 72.5 }))
    server.send(makeMessage('c-2', 'set_mute', { mute: true }))
    server.send(makeMessage('c-3', 'set_neutrafi', { enabled: false }))
    const state: State = last(ofType(events, 'state')).payload
    expect(state.volume).toBe(72.5)
    expect(state.mute).toBe(true)
    expect(state.neutrafiEnabled).toBe(false)
    expect(ofType(events, 'ack')).toHaveLength(3)
  })

  test('hold-to-bypass never turns Neutrafi off', async () => {
    await server.connect({ demo: true })
    server.send(makeMessage('c-1', 'bypass_hold', {}))
    let state: State = last(ofType(events, 'state')).payload
    expect(state.bypassed).toBe(true)
    expect(state.neutrafiEnabled).toBe(true)

    server.send(makeMessage('c-2', 'bypass_release', {}))
    state = last(ofType(events, 'state')).payload
    expect(state.bypassed).toBe(false)
    expect(state.neutrafiEnabled).toBe(true)
  })

  test('a hold while Neutrafi is off is a no-op', async () => {
    await server.connect({ demo: true })
    server.send(makeMessage('c-1', 'set_neutrafi', { enabled: false }))
    server.send(makeMessage('c-2', 'bypass_hold', {}))
    const state: State = last(ofType(events, 'state')).payload
    expect(state.bypassed).toBe(false)
    expect(state.neutrafiEnabled).toBe(false)
  })

  test('switches outputs and rejects an unknown one', async () => {
    await server.connect({ demo: true })
    const state = last(ofType(events, 'state')).payload
    expect(state.outputs?.length).toBeGreaterThan(1)
    const other = state.outputs!.find((output) => output.deviceId !== state.output?.deviceId)!
    server.send(makeMessage('c-1', 'switch_output', { deviceId: other.deviceId }))
    expect(last(ofType(events, 'state')).payload.output?.deviceId).toBe(other.deviceId)
    expect(last(ofType(events, 'ack')).payload.requestType).toBe('switch_output')
    server.send(makeMessage('c-2', 'switch_output', { deviceId: 'mock:missing' }))
    expect(last(ofType(events, 'error')).payload.code).toBe('not_available')
    expect(last(ofType(events, 'state')).payload.output?.deviceId).toBe(other.deviceId)
  })

  test('each output keeps its own profile, as on a real desktop', async () => {
    await server.connect({ demo: true })
    const play = (deviceId: string) => {
      server.send(makeMessage(`c-${deviceId}`, 'switch_output', { deviceId }))
      const state = last(ofType(events, 'state')).payload
      const active = state.profiles.find((profile) => profile.id === state.activeProfileId)
      expect(state.plays).toBe(active?.kind === 'none' ? 'Nothing to change' : active?.name)
      return active?.name
    }
    expect(play('mock:headphones')).toBe('HD 600 (imported)')
    expect(play('mock:desk-speakers')).toBe('Flat')
    server.send(makeMessage('c-1', 'switch_profile', { profileId: 'prf_studio' }))
    expect(play('mock:headphones')).toBe('HD 600 (imported)')
    expect(play('mock:desk-speakers')).toBe('Studio room')
  })

  test('switches profiles and rejects an unknown one', async () => {
    await server.connect({ demo: true })
    server.send(makeMessage('c-1', 'switch_profile', { profileId: 'prf_hd600' }))
    expect(last(ofType(events, 'state')).payload.activeProfileId).toBe('prf_hd600')
    expect(last(ofType(events, 'state')).payload.neutrafiEnabled).toBe(true)
    server.send(makeMessage('c-2', 'switch_profile', { profileId: 'prf_missing' }))
    expect(last(ofType(events, 'error')).payload.code).toBe('not_available')
  })

  test('acknowledges capture_ready for the joined survey', async () => {
    await server.connect({ demo: true })
    server.send(makeMessage('c-1', 'survey_join', { surveyId: 'srv_room01', role: 'phone_mic' }))
    const request = last(ofType(events, 'capture_request')).payload
    server.send(
      makeMessage('c-2', 'capture_ready', {
        surveyId: request.surveyId,
        pointId: request.pointId,
        capturedAtMs: 1790000000123,
      }),
    )
    expect(server.lastReady).toBe(request.pointId)
    const ack = last(ofType(events, 'ack'))
    expect(ack.payload.requestType).toBe('capture_ready')
    expect(ack.payload.replyTo).toBe('c-2')
  })

  test('rejects capture_ready before joining a survey', async () => {
    await server.connect({ demo: true })
    server.send(
      makeMessage('c-1', 'capture_ready', {
        surveyId: 'srv_room01',
        pointId: 'pt_003',
      }),
    )
    expect(last(ofType(events, 'error')).payload.code).toBe('survey_not_active')
  })

  test('runs the survey guidance, capture and result flow', async () => {
    await server.connect({ demo: true })
    server.send(makeMessage('c-1', 'survey_join', { surveyId: 'srv_room01', role: 'phone_mic' }))

    const guidance = last(ofType(events, 'position_guidance')).payload as PositionGuidance
    expect(guidance.pointIndex).toBe(3)
    expect(guidance.map.points).toHaveLength(9)
    expect(guidance.nextPoint.status).toBe('current')
    expect(guidance.guidance.text).toMatch(/^Move/)

    const request = last(ofType(events, 'capture_request')).payload
    expect(request.sampleRateHz).toBe(48000)
    expect(request.channels).toBe(1)
    expect(request.encoding).toBe('f32le')

    const chunk = pcmChunk(demoPcm(48000, 10))
    server.send(
      makeMessage('c-2', 'capture_upload', {
        surveyId: request.surveyId,
        pointId: request.pointId,
        sequence: 0,
        sampleCount: chunk.sampleCount,
        pcmBase64: chunk.base64,
        sha256: chunk.sha256,
        final: true,
      }),
    )

    const result = last(ofType(events, 'capture_result')).payload as CaptureResult
    expect(result.accepted).toBe(true)
    expect(result.metrics.snrDb).toBeGreaterThan(0)
    expect(result.uncertainty.improvedPct).toBeGreaterThan(0)

    server.nextPoint()
    const next = last(ofType(events, 'position_guidance')).payload as PositionGuidance
    expect(next.pointIndex).toBe(4)
  })

  test('ends the survey', async () => {
    await server.connect({ demo: true })
    server.send(makeMessage('c-1', 'survey_join', { role: 'phone_mic' }))
    server.endSurvey('completed')
    expect(last(ofType(events, 'survey_ended')).payload.reason).toBe('completed')
    expect(last(ofType(events, 'state')).payload.survey).toBeUndefined()
  })
})
