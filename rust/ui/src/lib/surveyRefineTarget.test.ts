import { beforeEach, describe, expect, it, vi } from 'vitest'
import { profileGet } from './api'
import { saveMockCapture } from './mock'
import { createSurveyEngine, roomApplyTarget } from './roomApi'
import { buildRoomTarget } from './roomTargets'
import { createDraft, loadRefineRecord, type SurveyEngine } from './survey'
import type { RoomTarget } from '@/types'

const WARM = buildRoomTarget('livingRoomWarm')
const FLAT = buildRoomTarget('studioFlat')
const RELAXED = buildRoomTarget('relaxed', { bassDb: 2, trebleDb: 0 })

/** Ends a survey aimed at `WARM` and returns the id of the room it saved. */
async function survey(): Promise<string> {
  const base = createDraft({ name: 'Den' })
  const draft = {
    ...base,
    roomTarget: WARM,
    points: base.points.map((point, index) =>
      index === 0 ? { ...point, captured: true, channels: { left: true, right: true } } : point,
    ),
  }
  for (const channel of ['left', 'right'] as const) {
    const handle = `${draft.id}/${draft.points[0].id}/${channel}`
    const capture = { handle, pointId: draft.points[0].id, label: 'Seat', channel }
    saveMockCapture(draft.id, { sampleRate: 48_000, preview: [], ...capture } as never)
  }
  const engine = createSurveyEngine({ initialDraft: draft })
  engine.resumeSurvey()
  await vi.waitFor(() => expect(engine.getState().draft.points[0].restored).toBe(true))
  return save(engine)
}

/** Designs and applies what an engine has measured; returns the id of the room. */
async function save(engine: SurveyEngine): Promise<string> {
  await engine.analyze()
  await engine.designCorrection()
  await engine.saveProfile()
  engine.acceptVerification()
  const { savedProfile, error } = engine.getState()
  expect(error).toBeNull()
  return savedProfile!.profileId!
}

/** Refine as the Calibrate page opens it, from what is stored. */
async function refine(profileId: string): Promise<SurveyEngine> {
  const { draft, ...record } = loadRefineRecord(profileId)!
  const engine = createSurveyEngine({ initialDraft: draft, refine: { profileId, ...record } })
  engine.refineSurvey()
  await vi.waitFor(() => expect(engine.getState().draft.points[0].restored).toBe(true))
  // The room is read beside the recordings.
  await new Promise((resolve) => setTimeout(resolve, 20))
  return engine
}

const targetOf = (engine: SurveyEngine): RoomTarget => engine.getState().draft.roomTarget

async function savedTarget(profileId: string) {
  const { correction } = await profileGet(profileId)
  return correction.mode === 'room' ? correction.target : null
}

describe('the target of a refine', () => {
  beforeEach(() => localStorage.clear())

  it('is the one the EQ page gave the room after the survey', async () => {
    const room = await survey()
    await roomApplyTarget(room, FLAT)
    const engine = await refine(room)
    expect(targetOf(engine)).toEqual(FLAT)
    // Applying the refine leaves the room with it.
    expect(await save(engine)).toBe(room)
    expect(await savedTarget(room)).toEqual(FLAT)
  })

  it('follows each later change on the EQ page', async () => {
    const room = await survey()
    await roomApplyTarget(room, FLAT)
    await save(await refine(room))
    await roomApplyTarget(room, RELAXED)
    expect(targetOf(await refine(room))).toEqual(RELAXED)
  })

  it('is the one picked in a refine that was left, until the room gets another', async () => {
    const room = await survey()
    await roomApplyTarget(room, FLAT)
    const left = await refine(room)
    left.setRoomTarget(RELAXED)
    left.exitSurvey(true)
    const resumed = await refine(room)
    expect(targetOf(resumed)).toEqual(RELAXED)
    resumed.exitSurvey(true)

    await roomApplyTarget(room, WARM)
    expect(targetOf(await refine(room))).toEqual(WARM)
  })

  it('is the one of the draft when the room cannot be read', async () => {
    const room = await survey()
    const { draft } = loadRefineRecord(room)!
    const engine = createSurveyEngine({ initialDraft: draft, refine: { profileId: 'gone' } })
    engine.refineSurvey()
    await vi.waitFor(() => expect(engine.getState().draft.points[0].restored).toBe(true))
    expect(targetOf(engine)).toEqual(WARM)
  })
})
