import { afterEach, describe, expect, it, vi } from 'vitest'
import { measurementClient } from '@/lib/measureApi'
import { createSurveyEngine } from '@/lib/roomApi'
import { doneFor } from '@/test/measureDone'
import { createDraft } from './draft'

afterEach(() => vi.restoreAllMocks())

/** A survey on Measure with a wired mic. */
async function measuring() {
  const draft = createDraft()
  const engine = createSurveyEngine({
    persist: false,
    initialDraft: {
      ...draft,
      setup: { ...draft.setup, input: 'UMIK-1', inputUid: 'mock-umik-1' },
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
})
