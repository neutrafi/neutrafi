import { createMockSurveyEngine } from '@/lib/mock'
import { describe, expect, it } from 'vitest'
import {
  createDraft,
  type AnalysisResult,
  type SurveyCapture,
  type SurveyChannel,
  type SurveyDraft,
} from '@/lib/survey'

function recording(draft: SurveyDraft, pointId: string, channel: SurveyChannel): SurveyCapture {
  return {
    handle: `${draft.id}/${pointId}/${channel}`,
    pointId,
    label: pointId,
    channel,
    sampleRate: 48_000,
    preview: [],
    peakDb: null,
    levelDb: null,
    directDelayMs: null,
    snrDb: null,
    rt60S: null,
    driftPpm: null,
    driftWarning: null,
    clipped: false,
  }
}

function draftFor(channelMode: 'stereo' | 'both', draft?: SurveyDraft): SurveyDraft {
  const base = draft ?? createDraft({ id: 'survey-restore-test' })
  return { ...base, setup: { ...base.setup, channelMode } }
}

/** The wizard saved these channels as done before the app closed. */
function savedDone(draft: SurveyDraft, indexes: number[]): SurveyDraft {
  return {
    ...draft,
    points: draft.points.map((point, index) =>
      indexes.includes(index)
        ? { ...point, captured: true, channels: { left: true, right: true } }
        : point,
    ),
  }
}

/** Resume a draft with the given restored recordings and return what analysis would receive. */
async function resumeWith(
  draft: SurveyDraft,
  restored: SurveyCapture[],
  failures: Array<{ position: string; channel: string; reason: string }> = [],
) {
  const analyzed: string[][] = []
  const engine = createMockSurveyEngine({
    persist: false,
    initialDraft: draft,
    providers: {
      restore: async () => ({ restored, failures }),
      analyze: async (_draft, captures) => {
        analyzed.push(captures.map((capture) => capture.handle))
        return { analysis: {} as AnalysisResult }
      },
    },
  })
  engine.resumeSurvey()
  await new Promise((resolve) => setTimeout(resolve, 0))
  await new Promise((resolve) => setTimeout(resolve, 0))
  await engine.analyze()
  return { state: engine.getState(), analyzed: analyzed.at(-1) ?? [] }
}

describe('restoring a resumed draft with its phone recordings', () => {
  it('marks a position done from a phone recording in a stereo draft and analyses its handle', async () => {
    const draft = draftFor('stereo')
    const { state, analyzed } = await resumeWith(draft, [recording(draft, 'p2', 'both')])
    const point = state.draft.points[2]
    expect(point.captured).toBe(true)
    expect(point.channels).toEqual({ left: true, right: true })
    expect(point.restoreError).toBeUndefined()
    expect(analyzed).toEqual([`${draft.id}/p2/both`])
  })

  it('keeps desktop left and right recordings exactly as before', async () => {
    const draft = savedDone(draftFor('stereo'), [0])
    const { state, analyzed } = await resumeWith(draft, [
      recording(draft, 'p0', 'left'),
      recording(draft, 'p0', 'right'),
    ])
    expect(state.draft.points[0].captured).toBe(true)
    expect([...analyzed].sort()).toEqual([`${draft.id}/p0/left`, `${draft.id}/p0/right`])
  })

  it('hands analysis one handle per position when the desktop kept the phone recording', async () => {
    // The desktop drops the losing side of a position before it reaches the wizard,
    // so a position captured both ways is analysed once.
    const draft = savedDone(draftFor('stereo'), [3])
    const { analyzed } = await resumeWith(draft, [
      recording(draft, 'p1', 'both'),
      recording(draft, 'p3', 'left'),
      recording(draft, 'p3', 'right'),
    ])
    expect(analyzed.filter((handle) => handle.includes('/p1/'))).toEqual([`${draft.id}/p1/both`])
    expect(analyzed).toHaveLength(3)
  })

  it('accepts a phone recording in a summed draft and leaves other positions pending', async () => {
    const draft = draftFor('both')
    const { state, analyzed } = await resumeWith(draft, [recording(draft, 'p0', 'both')])
    expect(state.draft.points[0].captured).toBe(true)
    expect(state.draft.points[1].captured).toBe(false)
    expect(analyzed).toEqual([`${draft.id}/p0/both`])
  })

  it('ignores a recording whose handle belongs to another survey', async () => {
    const draft = draftFor('stereo')
    const foreign = { ...recording(draft, 'p4', 'both'), handle: 'srv_other/p4/both' }
    const { state, analyzed } = await resumeWith(draft, [foreign])
    expect(state.draft.points[4].captured).toBe(false)
    expect(analyzed).toEqual([])
  })

  it('reports a saved position with no surviving recording as missing', async () => {
    const draft = draftFor('stereo')
    const seeded = {
      ...draft,
      points: draft.points.map((point, index) =>
        index === 5 ? { ...point, captured: true, channels: { left: true, right: true } } : point,
      ),
    }
    const { state } = await resumeWith(seeded, [])
    expect(state.draft.points[5].captured).toBe(false)
    expect(state.draft.points[5].restoreError).toBe('recording is missing')
  })
})
