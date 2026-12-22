import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { doneFor } from '@/test/measureDone'
import { measurementClient } from './measureApi'
import { createMockSurveyEngine } from './mock'
import { capturePosition } from './roomApi'
import {
  createDraft,
  type AnalysisResult,
  type SurveyCapture,
  type SurveyDraft,
  type SurveyEngine,
} from './survey'
import { transport } from './transport'

/** The recordings the desktop keeps on disk, by handle. */
const files = new Map<string, SurveyCapture>()
let clipped = false

beforeEach(() => {
  files.clear()
  clipped = false
  vi.spyOn(measurementClient, 'capture').mockImplementation((request) => {
    const done = doneFor(request, clipped)
    // The desktop writes the recording before anyone judges it.
    files.set(done.capture!.handle, { ...done.capture!, channel: 'both' })
    return Promise.resolve({ ...done, clipped })
  })
  vi.spyOn(transport, 'invoke').mockImplementation(((command: string, args: unknown) => {
    if (command === 'capture_release_handles') {
      for (const handle of (args as { handles: string[] }).handles) files.delete(handle)
    }
    return Promise.resolve(0)
  }) as typeof transport.invoke)
})
afterEach(() => vi.restoreAllMocks())

function summedDraft(): SurveyDraft {
  const base = createDraft({ id: 'survey-refused' })
  return { ...base, setup: { ...base.setup, inputUid: 'mic', channelMode: 'both' } }
}

function engineFor(initialDraft: SurveyDraft, refine = false): SurveyEngine {
  return createMockSurveyEngine({
    persist: false,
    initialDraft,
    ...(refine ? { refine: { profileId: 'room-1' } } : {}),
    providers: {
      capture: (draft, point, channel) => capturePosition(draft, point, channel),
      restore: () => Promise.resolve({ restored: [...files.values()], failures: [] }),
      analyze: () => Promise.resolve({ analysis: {} as AnalysisResult }),
    },
  })
}

/** Open the draft again, as after a restart, and return the measured spots. */
async function spotsAfterReopening(draft: SurveyDraft, refine = false): Promise<string[]> {
  const engine = engineFor(draft, refine)
  if (refine) engine.refineSurvey()
  else engine.resumeSurvey()
  await vi.waitFor(() => expect(engine.getState().busy).toBeNull())
  return engine
    .getState()
    .draft.points.filter((point) => point.captured)
    .map((point) => point.id)
}

async function opened(draft: SurveyDraft, refine = false): Promise<SurveyEngine> {
  const engine = engineFor(draft, refine)
  if (refine) engine.refineSurvey()
  else engine.resumeSurvey()
  await vi.waitFor(() => expect(engine.getState().busy).toBeNull())
  return engine
}

describe('a recording the survey refused does not come back when it is opened again', () => {
  it('after a clipped sweep', async () => {
    const engine = await opened(summedDraft())
    await engine.capturePoint()
    clipped = true
    await engine.capturePoint()
    expect(engine.getState().error).toContain('clipped')
    expect(await spotsAfterReopening(engine.getState().draft)).toEqual(['p0'])
  })

  it('after the mic moved during the sweep', async () => {
    const engine = await opened(summedDraft())
    await engine.capturePoint()
    await engine.capturePoint()
    // The second rejection of a spot waits for the person instead of measuring again.
    await engine.rejectCapture('p1', 'moved')
    await engine.rejectCapture('p1', 'moved')
    expect(await spotsAfterReopening(engine.getState().draft)).toEqual(['p0'])
  })

  it('after a spot was skipped', async () => {
    const engine = await opened(summedDraft())
    await engine.capturePoint()
    await engine.capturePoint()
    engine.skipPoint('p1')
    expect(await spotsAfterReopening(engine.getState().draft)).toEqual(['p0'])
  })

  it('except a saved spot that was skipped in a refine nobody kept', async () => {
    const first = await opened(summedDraft())
    await first.capturePoint()
    await first.capturePoint()
    const record = first.getState().draft
    const refine = await opened(record, true)
    await refine.capturePoint()
    refine.skipPoint('p1')
    refine.skipPoint('p2')
    refine.exitSurvey(false)
    expect(await spotsAfterReopening(record, true)).toEqual(['p0', 'p1'])
  })
})
