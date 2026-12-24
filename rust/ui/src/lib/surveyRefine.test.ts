import { saveMockCapture, MOCK_INPUT_DEVICES, createMockSurveyEngine } from '@/lib/mock'
import { beforeEach, describe, expect, it, vi } from 'vitest'
import { releaseRefine, restoreSurvey } from '@/lib/capturePersistence'
import { buildRoomTarget } from '@/lib/roomTargets'

import {
  DRAFT_STORAGE_KEY,
  OUTPUT_CHANGED,
  STEP_INDEX,
  createDraft,
  loadRefineRecord,
  saveRefineRecord,
  type AnalysisResult,
  type SavedRoomProfile,
  type SurveyCapture,
  type SurveyDraft,
  type SurveyProviders,
} from '@/lib/survey'

const PROFILE_ID = 'room-den'

function recording(draft: SurveyDraft, pointId: string, channel: 'left' | 'right'): SurveyCapture {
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

/** A finished survey: seven spots measured, spot 8 skipped, spot 3 removed on Results. */
function finishedDraft(id = 'survey-refine-test'): SurveyDraft {
  const base = createDraft({ id })
  return {
    ...base,
    step: 'apply',
    finishedEarly: true,
    points: base.points.map((point, index) => ({
      ...point,
      captured: index < 7,
      channels: index < 7 ? { left: true, right: true } : {},
      skipped: index === 7,
      active: index !== 2,
    })),
  }
}

function recordingsOf(draft: SurveyDraft): SurveyCapture[] {
  return draft.points
    .filter((point) => point.captured)
    .flatMap((point) => [recording(draft, point.id, 'left'), recording(draft, point.id, 'right')])
}

function savedProfile(): SavedRoomProfile {
  return {
    version: 1,
    name: 'Den',
    points: 7,
    activePoints: 6,
    verifiedAt: 0,
    rmsDb: 1.4,
    rt60S: 0.31,
    safetyGainDb: -4.5,
    stale: false,
    profileId: PROFILE_ID,
  }
}

function providersFor(draft: SurveyDraft, extra: Partial<SurveyProviders> = {}) {
  const release = vi.fn<(draft: SurveyDraft) => Promise<void>>(async () => undefined)
  const save = vi.fn<(input: { profileId?: string }) => Promise<SavedRoomProfile>>(async () =>
    savedProfile(),
  )
  const analyzed: string[][] = []
  const providers: SurveyProviders = {
    restore: async () => ({ restored: recordingsOf(draft), failures: [] }),
    analyze: async (_draft, captures) => {
      analyzed.push(captures.map((capture) => capture.handle))
      return { analysis: {} as AnalysisResult }
    },
    save,
    release,
    ...extra,
  }
  return { providers, release, save, analyzed }
}

const settle = async () => {
  for (let i = 0; i < 4; i += 1) await new Promise((resolve) => setTimeout(resolve, 0))
}

describe('keeping a finished survey refinable', () => {
  beforeEach(() => window.localStorage.clear())

  it('keeps a refine record on accept and releases nothing', async () => {
    const draft = finishedDraft()
    const { providers, release } = providersFor(draft)
    const engine = createMockSurveyEngine({ initialDraft: draft, providers })
    engine.resumeSurvey()
    await settle()
    await engine.saveProfile()
    engine.acceptVerification()
    // Later commits never bring the finished survey back as a draft to resume.
    engine.dismissError()

    expect(release).not.toHaveBeenCalled()
    expect(loadRefineRecord(PROFILE_ID)?.draft.id).toBe(draft.id)
    expect(window.localStorage.getItem(DRAFT_STORAGE_KEY)).toBeNull()
    engine.exitSurvey(false)
    expect(release).not.toHaveBeenCalled()
  })

  it('keeps the survey as soon as the filter is saved, also when the page closes then', async () => {
    const draft = finishedDraft()
    const { providers, release } = providersFor(draft)
    const engine = createMockSurveyEngine({ initialDraft: draft, providers })
    engine.resumeSurvey()
    await settle()
    const saving = engine.saveProfile()
    engine.dispose()
    await saving

    expect(loadRefineRecord(PROFILE_ID)?.draft.id).toBe(draft.id)
    expect(window.localStorage.getItem(DRAFT_STORAGE_KEY)).toBeNull()
    expect(release).not.toHaveBeenCalled()
  })

  it('keeps the recordings of the saved room when a later change is discarded', async () => {
    const draft = finishedDraft()
    const { providers, release } = providersFor(draft)
    const engine = createMockSurveyEngine({ initialDraft: draft, providers })
    engine.resumeSurvey()
    await settle()
    await engine.saveProfile()
    engine.setCorrection({ amount: 0.5 })
    engine.exitSurvey(false)

    expect(window.localStorage.getItem(DRAFT_STORAGE_KEY)).toBeNull()
    expect(loadRefineRecord(PROFILE_ID)?.draft.id).toBe(draft.id)
    expect(release).not.toHaveBeenCalled()
  })

  it('leaves the named targets to the profile, which may change them later', async () => {
    const target = buildRoomTarget('studioFlat')
    const draft = {
      ...finishedDraft(),
      savedTargets: [{ name: 'Weekend', target }],
      customTargetName: 'Weekend',
    }
    const engine = createMockSurveyEngine({
      initialDraft: draft,
      providers: providersFor(draft).providers,
    })
    engine.resumeSurvey()
    await settle()
    await engine.saveProfile()
    engine.acceptVerification()

    const kept = loadRefineRecord(PROFILE_ID)?.draft
    expect(kept?.savedTargets).toBeUndefined()
    expect(kept?.customTargetName).toBeUndefined()
  })

  it('releases the older survey when a newer one replaces its refine record', async () => {
    const older = finishedDraft('survey-older')
    saveRefineRecord(PROFILE_ID, { draft: older })
    const draft = finishedDraft()
    const { providers, release } = providersFor(draft)
    const engine = createMockSurveyEngine({ persist: false, initialDraft: draft, providers })
    engine.resumeSurvey()
    await settle()
    await engine.saveProfile()
    engine.acceptVerification()

    expect(release).toHaveBeenCalledTimes(1)
    expect(release.mock.calls[0][0].id).toBe('survey-older')
    expect(loadRefineRecord(PROFILE_ID)?.draft.id).toBe(draft.id)
  })

  it('releases a survey without recordings and keeps no record', async () => {
    const draft = finishedDraft()
    const { providers, release } = providersFor(draft, {
      restore: async () => ({ restored: [], failures: [] }),
    })
    const engine = createMockSurveyEngine({ persist: false, initialDraft: draft, providers })
    engine.resumeSurvey()
    await settle()
    await engine.saveProfile()
    engine.acceptVerification()

    expect(release).toHaveBeenCalledTimes(1)
    expect(loadRefineRecord(PROFILE_ID)).toBeNull()
  })

  it('frees the kept captures when the profile is deleted', async () => {
    const draft = finishedDraft()
    saveRefineRecord(PROFILE_ID, { draft })
    for (const capture of recordingsOf(draft)) saveMockCapture(draft.id, capture)

    await releaseRefine(PROFILE_ID)

    expect(loadRefineRecord(PROFILE_ID)).toBeNull()
    expect((await restoreSurvey(draft.id)).restored).toEqual([])
  })
})

describe('refining a saved survey', () => {
  beforeEach(() => window.localStorage.clear())

  function refineEngine(draft: SurveyDraft, extra: Partial<SurveyProviders> = {}) {
    const record = { draft, seatAnchor: { xM: 0.1, yM: 1.9 } }
    const spies = providersFor(draft, extra)
    const engine = createMockSurveyEngine({
      initialDraft: record.draft,
      refine: { profileId: PROFILE_ID, seatAnchor: record.seatAnchor },
      providers: spies.providers,
    })
    engine.refineSurvey()
    return { engine, ...spies }
  }

  it('opens at Measure with the kept spots and averages the ticked ones', async () => {
    const draft = finishedDraft()
    const { engine, analyzed, save } = refineEngine(draft)
    await settle()
    const state = engine.getState()

    expect(state.stepIndex).toBe(STEP_INDEX.measure)
    expect(state.refine).toEqual({ profileId: PROFILE_ID, kept: 7 })
    expect(state.seatAnchor).toEqual({ xM: 0.1, yM: 1.9 })
    expect(state.draft.finishedEarly).toBe(false)
    // The skipped spot can be measured now; the removed spot stays out (R2).
    expect(state.draft.points[7].skipped).toBe(false)
    expect(state.draft.points[2].active).toBe(false)
    expect(state.draft.points.filter((point) => point.captured)).toHaveLength(7)

    await engine.analyze()
    expect([...(analyzed.at(-1) ?? [])].sort()).toEqual(
      recordingsOf(draft)
        .filter((capture) => capture.pointId !== draft.points[2].id)
        .map((capture) => capture.handle)
        .sort(),
    )
    await engine.saveProfile()
    expect(save.mock.calls[0][0].profileId).toBe(PROFILE_ID)
    // A refine is never stored as a draft to resume.
    expect(window.localStorage.getItem(DRAFT_STORAGE_KEY)).toBeNull()
  })

  it('asks before it adds spots on another output, then goes back to setup', async () => {
    const draft = finishedDraft()
    const { engine } = refineEngine(draft, {
      listInputs: async () => MOCK_INPUT_DEVICES.map((device) => ({ ...device })),
      defaultOutput: async () => ({ uid: 'other-output', outputChannels: 2, name: 'TV' }),
    })
    await engine.loadDevices()
    await settle()
    const asked = engine.getState()
    expect(asked.stepIndex).toBe(STEP_INDEX.measure)
    expect(asked.draft.setup.outputUid).toBe(draft.setup.outputUid)
    expect(asked.pendingOutput?.to).toEqual({ uid: 'other-output', name: 'TV', outputChannels: 2 })

    engine.confirmOutput()
    const state = engine.getState()
    expect(state.pendingOutput).toBeNull()
    expect(state.stepIndex).toBe(STEP_INDEX.setup)
    expect(state.error).toBe(OUTPUT_CHANGED)
    expect(state.draft.setup.outputUid).toBe('other-output')
    expect(state.draft.points.filter((point) => point.captured)).toHaveLength(7)
  })

  it('stays at Measure when the output is the same', async () => {
    const draft = finishedDraft()
    const { engine } = refineEngine(draft, {
      listInputs: async () => MOCK_INPUT_DEVICES.map((device) => ({ ...device })),
      defaultOutput: async () => ({ uid: draft.setup.outputUid, outputChannels: 2 }),
    })
    await engine.loadDevices()
    await settle()

    expect(engine.getState().stepIndex).toBe(STEP_INDEX.measure)
    expect(engine.getState().error).toBeNull()
  })

  it('keeps the refine record and its captures when the refine is discarded', async () => {
    const draft = finishedDraft()
    saveRefineRecord(PROFILE_ID, { draft })
    const { engine, release } = refineEngine(draft)
    await settle()
    engine.exitSurvey(false)

    expect(release).not.toHaveBeenCalled()
    expect(loadRefineRecord(PROFILE_ID)?.draft.points[7].skipped).toBe(true)
  })
})
