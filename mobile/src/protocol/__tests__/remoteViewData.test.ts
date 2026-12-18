import { parseMessage } from '../messages'
import { narrowRemoteViewData } from '../remoteViewData'

function remoteView(view: string, data: unknown) {
  return JSON.stringify({
    protocol: 'neutrafi.remote',
    version: 1,
    id: 'rv-1',
    type: 'remote_view',
    payload: { surveyId: 'srv_1', revision: 2, view, actions: [], data },
  })
}

describe('remote_view data narrowing', () => {
  test('passes valid fields and unknown keys through, drops wrong-typed fields', () => {
    const data = narrowRemoteViewData('levels', {
      title: 'Levels',
      prompt: 7,
      meter: { levelDb: -12, tone: 'loud', extra: true },
      note: 'kept',
    })
    expect(data).toEqual({
      title: 'Levels',
      body: undefined,
      prompt: undefined,
      meter: { levelDb: -12, tone: undefined, extra: true },
      note: 'kept',
    })
  })

  test('drops non-finite numbers and malformed list entries', () => {
    const data = narrowRemoteViewData('speakers', {
      speakers: [{ side: 'left', state: 'found' }, 'oops', null, { side: 'right' }],
      spacingM: Number.NaN,
    })
    expect(data.speakers).toEqual([
      { side: 'left', state: 'found' },
      { side: 'right', state: undefined },
    ])
    expect(data.spacingM).toBeUndefined()
  })

  test('ring state is one of todo, next, done', () => {
    const data = narrowRemoteViewData('measure', {
      rings: [{ state: 'next' }, { state: 'active' }],
    })
    expect(data.rings?.map((ring) => ring.state)).toEqual(['next', undefined])
  })

  test('a view with a non-object field narrows that field away', () => {
    expect(narrowRemoteViewData('listen', { blind: 'x', labels: { a: 'X' } })).toMatchObject({
      blind: undefined,
      labels: { a: 'X', b: undefined },
    })
  })

  test('parseMessage narrows data on arrival and still rejects a non-object', () => {
    const message = parseMessage(
      remoteView('apply', { title: 'Apply', status: 'verified', rogue: 1 }),
    )
    if (message.type !== 'remote_view') throw new Error('expected remote_view')
    expect(message.payload.view).toBe('apply')
    expect(message.payload.data).toMatchObject({ title: 'Apply', status: 'verified', rogue: 1 })
    expect(() => parseMessage(remoteView('apply', []))).toThrow(/data/)
  })
})
