import { afterEach, describe, expect, it, vi } from 'vitest'
import { transport } from '@/lib/transport'
import type { SurveyCapture } from './types'
import { createDraft } from './draft'
import { createMockSurveyEngine } from '@/lib/mock'

const invoke = vi.spyOn(transport, 'invoke').mockResolvedValue(0)
afterEach(() => invoke.mockClear())

/** Wait until the restore has put the record's recordings in the engine. */
const restored = (engine: ReturnType<typeof createMockSurveyEngine>) =>
  vi.waitFor(() =>
    expect(engine.getState().draft.points.find((point) => point.id === 'p0')?.restored).toBe(true),
  )

describe('discarding a refine', () => {
  it('frees only the spots the refine added, and keeps the record and kept drafts', async () => {
    const base = createDraft()
    // p0 is in the saved record with both channels; p1 is a spot this refine adds.
    const draft = {
      ...base,
      points: base.points.map((point, index) =>
        index === 0 ? { ...point, captured: true, channels: { left: true, right: true } } : point,
      ),
    }
    const handle = (pointId: string, channel: string) => `${draft.id}/${pointId}/${channel}`
    const capture = (pointId: string, channel: string) =>
      ({ handle: handle(pointId, channel), pointId, channel }) as unknown as SurveyCapture
    const providers = {
      restore: () =>
        Promise.resolve({
          // A "both" recording is accepted even when the record never saved the spot.
          restored: [capture('p0', 'left'), capture('p1', 'both')],
          failures: [],
        }),
    }
    const engine = createMockSurveyEngine({
      persist: false,
      initialDraft: draft,
      refine: { profileId: 'room-1' },
      providers,
    })
    engine.refineSurvey()
    await restored(engine)

    engine.exitSurvey(true)
    expect(invoke).not.toHaveBeenCalled()

    const again = createMockSurveyEngine({
      persist: false,
      initialDraft: draft,
      refine: { profileId: 'room-1' },
      providers,
    })
    again.refineSurvey()
    await restored(again)
    again.exitSurvey(false)
    expect(invoke).toHaveBeenCalledWith('capture_release_handles', {
      surveyId: draft.id,
      handles: [handle('p1', 'both')],
    })
  })
})
