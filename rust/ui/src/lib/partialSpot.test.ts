import { afterEach, expect, it, vi } from 'vitest'
import type * as Api from './api'
import { ApiError, call } from './api'
import { measurementClient } from './measureApi'
import { createSurveyEngine } from './roomApi'
import { createDraft } from './survey'
import { doneFor } from '@/test/measureDone'

vi.mock('./api', async (original) => {
  const actual = await original<typeof Api>()
  return { ...actual, call: vi.fn(actual.call) }
})

afterEach(() => vi.restoreAllMocks())

it('leaves a spot measured on one speaker only out of the average', async () => {
  const base = createDraft()
  const setup = { ...base.setup, input: 'UMIK-1', inputUid: 'mock-umik-1' }
  const engine = createSurveyEngine({
    persist: false,
    initialDraft: { ...base, setup, step: 'measure' },
  })
  engine.resumeSurvey()
  await vi.waitFor(() => expect(engine.getState().busy).toBeNull())
  const [seat, , cut] = base.points
  const capture = vi.spyOn(measurementClient, 'capture')
  capture.mockImplementation(async (request) => {
    if (request.capture?.pointId === cut.id && request.capture.channel === 'right') {
      throw new ApiError({ code: 'measure.backend', message: 'The output is gone.' })
    }
    return doneFor(request)
  })
  for (let spot = 0; spot < 3; spot += 1) await engine.capturePoint()
  expect(engine.getState().draft.points[2]).toMatchObject({
    captured: false,
    channels: { left: true },
  })

  await engine.analyze()

  const analysed = vi
    .mocked(call)
    .mock.calls.filter(([command]) => command === 'room_analyze_captures')
    .at(-1)?.[1]
  const handles = analysed?.handles as string[]
  expect(handles).toHaveLength(4)
  expect(handles).toContain(`${base.id}/${seat.id}/left`)
  expect(handles).not.toContain(`${base.id}/${cut.id}/left`)
})
