import { isClientMessage, isServerEvent, parseMessage } from '../messages'

function env(type: string, payload: unknown): string {
  return JSON.stringify({ protocol: 'neutrafi.remote', version: 1, id: 't-1', type, payload })
}

const hello = (capabilities: unknown[]) =>
  env('hello', { clientName: 'Phone', clientVersion: '1.0.0', platform: 'ios', capabilities })

describe('protocol v1.3', () => {
  test('unknown capability names are dropped', () => {
    const message = parseMessage(hello(['control', 'future_thing', 'mic_stream']))
    expect(message.type).toBe('hello')
    if (message.type !== 'hello') return
    expect(message.payload.capabilities).toEqual(['control', 'mic_stream'])
  })

  test('capability entries must still be strings', () => {
    expect(() => parseMessage(hello(['control', 42]))).toThrow()
  })

  test('remote_action values are checked per action', () => {
    const action = (name: string, value?: unknown) =>
      env('remote_action', {
        surveyId: 'srv_1',
        revision: 3,
        action: name,
        ...(value === undefined ? {} : { value }),
      })
    expect(parseMessage(action('retry')).type).toBe('remote_action')
    expect(parseMessage(action('pick_target', { targetId: 'living_room_warm' })).type).toBe(
      'remote_action',
    )
    expect(parseMessage(action('fine_tune', { bassDb: -6, trebleDb: 6 })).type).toBe(
      'remote_action',
    )
    expect(() => parseMessage(action('retry', {}))).toThrow()
    expect(() => parseMessage(action('pick_target'))).toThrow()
    expect(() => parseMessage(action('fine_tune', { bassDb: 7, trebleDb: 0 }))).toThrow()
    expect(() => parseMessage(action('choose_area', { area: 'kitchen' }))).toThrow()
    expect(() => parseMessage(action('blind_answer', { trialId: 't1', answer: 'z' }))).toThrow()
    expect(() => parseMessage(action('dance'))).toThrow()
  })

  test('remote_view rejects repeated or too many actions', () => {
    const view = (actions: string[]) =>
      env('remote_view', { surveyId: 'srv_1', revision: 1, view: 'measure', actions, data: {} })
    expect(parseMessage(view(['retry', 'skip'])).type).toBe('remote_view')
    expect(() => parseMessage(view(['retry', 'retry']))).toThrow()
    const many = Array.from({ length: 17 }, () => 'retry')
    expect(() => parseMessage(view(many))).toThrow()
  })

  test('mic_stream_request limits', () => {
    const request = (over: Record<string, unknown>) =>
      env('mic_stream_request', {
        surveyId: 'srv_1',
        streamNo: 1,
        purpose: 'level',
        sampleRateHz: 48000,
        encoding: 'f32le',
        frameSamples: 480,
        maxSeconds: 900,
        ...over,
      })
    expect(parseMessage(request({})).type).toBe('mic_stream_request')
    expect(() => parseMessage(request({ frameSamples: 479 }))).toThrow()
    expect(() => parseMessage(request({ sampleRateHz: 44100 }))).toThrow()
    expect(() => parseMessage(request({ streamNo: 0 }))).toThrow()
    expect(() => parseMessage(request({ maxSeconds: 901 }))).toThrow()
  })

  test('position_update ranges', () => {
    const update = (xM: number) =>
      env('position_update', {
        surveyId: 'srv_1',
        xM,
        yM: 1,
        uncertaintyM: 0.1,
        tracking: 'searching',
        still: false,
      })
    expect(parseMessage(update(0)).type).toBe('position_update')
    expect(() => parseMessage(update(-0.1))).toThrow()
  })

  test('mic_stream_stop travels both ways', () => {
    const stop = parseMessage(env('mic_stream_stop', { surveyId: 'srv_1', streamNo: 2 }))
    expect(isClientMessage(stop)).toBe(true)
    expect(isServerEvent(stop)).toBe(true)
    const motion = parseMessage(env('motion_state', { surveyId: 'srv_1', still: true }))
    expect(isClientMessage(motion)).toBe(true)
    expect(isServerEvent(motion)).toBe(false)
  })
})
