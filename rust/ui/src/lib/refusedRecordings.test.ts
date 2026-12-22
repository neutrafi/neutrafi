import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { doneFor } from '@/test/measureDone'
import { captureProblem } from './autoCapture'
import { measurementClient, type MeasureTake } from './measureApi'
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
/** Bass over the room noise, per speaker, in dB. */
let bass: Record<string, number> = {}

beforeEach(() => {
  files.clear()
  clipped = false
  bass = {}
  vi.spyOn(measurementClient, 'capture').mockImplementation((request) => {
    const done = doneFor(request, clipped)
    // The desktop writes the recording before anyone judges it.
    files.set(done.capture!.handle, { ...done.capture!, channel: 'both' })
    const lowDb = bass[done.capture!.channel] ?? 40
    const bandSnr = { lowDb, midDb: 40, highDb: 40, passes: lowDb >= 20, bassFails: lowDb < 20 }
    return Promise.resolve({ ...done, clipped, takes: [{ bandSnr } as MeasureTake] })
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

describe('a spot with one speaker lost in the noise', () => {
  it.each(['left', 'right'])('is not measured when it is the %s one', async (channel) => {
    const base = summedDraft()
    const draft = { ...base, setup: { ...base.setup, channelMode: 'stereo' as const } }
    const engine = await opened(draft)
    // The amplifier of one speaker is off: its sweep records room noise only.
    bass = { [channel]: 1 }
    await engine.capturePoint()
    const { lastCapture, draft: after, error } = engine.getState()
    expect(after.points[0].captured).toBe(false)
    expect(error).toContain('noise')
    expect(captureProblem(lastCapture, null)).toBe('noisy')
    expect([...files.keys()].filter((handle) => handle.endsWith(channel))).toEqual([])
  })
})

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
