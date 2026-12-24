import { afterEach, describe, expect, it, vi } from 'vitest'
import { measurementClient } from '@/lib/measureApi'
import * as api from '@/lib/api'
import { resetMockBackend, simulateRemotePhoneJoin } from '@/lib/mock'
import { capturePosition, createSurveyEngine } from '@/lib/roomApi'
import { doneFor } from '@/test/measureDone'
import { createDraft } from './draft'
import type { SurveySetup } from './types'

afterEach(() => vi.restoreAllMocks())

/** A survey on Measure, with a wired mic unless `setup` says otherwise. */
async function measuring(setup: Partial<SurveySetup> = {}) {
  const draft = createDraft()
  const engine = createSurveyEngine({
    persist: false,
    initialDraft: {
      ...draft,
      setup: { ...draft.setup, input: 'UMIK-1', inputUid: 'mock-umik-1', ...setup },
      step: 'measure',
    },
  })
  engine.resumeSurvey()
  await vi.waitFor(() => expect(engine.getState().busy).toBeNull())
  return engine
}

describe('measuring a spot', () => {
  it('starts one sweep for a double tap', async () => {
    const engine = await measuring()
    const capture = vi
      .spyOn(measurementClient, 'capture')
      .mockImplementation(async (request) => doneFor(request))
    await Promise.all([engine.capturePoint(), engine.capturePoint()])
    expect(capture.mock.calls.map(([request]) => request.capture?.channel)).toEqual([
      'left',
      'right',
    ])
    expect(engine.getState()).toMatchObject({ busy: null, error: null })
  })

  it('stops between its two speakers too', async () => {
    const engine = await measuring()
    const capture = vi.spyOn(measurementClient, 'capture').mockImplementation(async (request) => {
      // The left sweep is over, but the page has not heard of it yet.
      await engine.cancelCapture()
      return doneFor(request)
    })
    await engine.capturePoint()
    expect(capture.mock.calls.map(([request]) => request.capture?.channel)).toEqual(['left'])
    expect(engine.getState()).toMatchObject({ busy: null, lastCapture: { cancelled: true } })

    // The next try measures the speaker that is still missing.
    capture.mockImplementation(async (request) => doneFor(request))
    await engine.capturePoint()
    expect(capture.mock.calls.at(-1)?.[0].capture?.channel).toBe('right')
    expect(engine.getState().draft.points[0].captured).toBe(true)
  })

  it('measures at the rate of the first spot after a phone gives way to a wired mic', async () => {
    resetMockBackend()
    await api.remoteEnable()
    const engine = await measuring({ micSource: 'phone', sampleRate: 44_100 })
    await api.remoteSurveyStart('Room', 9, [0, 1], engine.getState().draft.id)
    simulateRemotePhoneJoin()
    await engine.capturePoint()
    expect(engine.getState().draft.points[0].captured).toBe(true)

    await engine.loadDevices()
    engine.setInput('mock-volt-2')
    engine.setSetup({ micSource: 'device' })
    const capture = vi
      .spyOn(measurementClient, 'capture')
      .mockImplementation(async (request) => doneFor(request))
    const { draft } = engine.getState()
    await capturePosition(draft, draft.points[1], 'left')
    expect(capture.mock.calls[0][0]).toMatchObject({ inputUid: 'mock-volt-2', sampleRate: 48_000 })
  })
})
