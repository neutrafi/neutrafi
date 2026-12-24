import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import type * as Api from '@/lib/api'
import { call } from '@/lib/api'
import { measurementClient } from '@/lib/measureApi'
import { buildAnalysis } from '@/lib/mock'
import { createSurveyEngine } from '@/lib/roomApi'
import { doneFor } from '@/test/measureDone'
import { createDraft } from './draft'
import { createSurveyEngineCore } from './engine'
import type { AnalysisResult, SurveyCapture, SurveyDraft } from './types'

vi.mock('@/lib/api', async (original) => {
  const actual = await original<typeof Api>()
  return { ...actual, call: vi.fn(actual.call) }
})

beforeEach(() => window.localStorage.clear())
afterEach(() => vi.restoreAllMocks())

function measuring(): SurveyDraft {
  const draft = createDraft()
  const setup = { ...draft.setup, input: 'UMIK-1', inputUid: 'mock-umik-1' }
  return { ...draft, setup, step: 'measure' }
}

/** The spots of the last analysis the desktop was asked for. */
function analysedSpots(): string[] {
  const handles = vi
    .mocked(call)
    .mock.calls.filter(([command]) => command === 'room_analyze_captures')
    .at(-1)?.[1]?.handles as string[]
  return [...new Set(handles.map((handle) => handle.split('/')[1]))]
}

describe('ticking a spot on Results', () => {
  it('leaves an unticked spot out of everything that is made from the average', async () => {
    const draft = measuring()
    const engine = createSurveyEngine({ persist: false, initialDraft: draft })
    engine.resumeSurvey()
    await vi.waitFor(() => expect(engine.getState().busy).toBeNull())
    vi.spyOn(measurementClient, 'capture').mockImplementation(async (r) => doneFor(r))
    for (let spot = 0; spot < 5; spot += 1) await engine.capturePoint()
    const all = draft.points.slice(0, 5).map((point) => point.id)
    const without = all.filter((id) => id !== all[1])

    engine.togglePoint(all[1])
    expect(engine.getState().convergence).toBeNull()
    await engine.analyze()
    expect(analysedSpots()).toEqual(without)
    expect(engine.getState().convergence?.spots).toBe(4)
    await engine.designCorrection()
    await engine.saveProfile()
    expect(engine.getState().savedProfile).toMatchObject({ points: 5, activePoints: 4 })

    engine.togglePoint(all[1])
    await engine.analyze()
    expect(analysedSpots()).toEqual(all)
    expect(engine.getState().convergence?.spots).toBe(5)
  })

  it('starts over when a spot is left out while the average is worked out', async () => {
    const draft = measuring()
    const asked: string[][] = []
    const answers: Array<() => void> = []
    const engine = createSurveyEngineCore({
      persist: false,
      initialDraft: draft,
      providers: {
        capture: async (_draft, point, channel) => ({
          capture: {
            handle: `${point.id}/${channel}`,
            pointId: point.id,
            channel,
          } as SurveyCapture,
          summary: { pointId: point.id, channel, accepted: true, message: '' },
        }),
        analyze: (current, captures) => {
          asked.push([...new Set(captures.map((capture) => capture.pointId))])
          const analysis: AnalysisResult = buildAnalysis(current)
          return new Promise((resolve) => answers.push(() => resolve({ analysis })))
        },
      },
    })
    engine.resumeSurvey()
    for (let spot = 0; spot < 4; spot += 1) await engine.capturePoint()
    asked.length = 0
    answers.length = 0
    const [, second] = draft.points

    void engine.analyze()
    engine.togglePoint(second.id)
    answers.shift()?.()
    await vi.waitFor(() => expect(asked).toHaveLength(2))
    expect(engine.getState()).toMatchObject({ analysis: null, busy: 'analysis' })
    expect(asked[1]).not.toContain(second.id)

    answers.shift()?.()
    await vi.waitFor(() => expect(engine.getState().busy).toBeNull())
    expect(engine.getState().analysis?.active).toBe(3)
    expect(asked).toHaveLength(2)
  })
})
