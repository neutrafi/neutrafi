import { afterEach, describe, expect, it, vi } from 'vitest'
import {
  createDraft,
  createInitialState,
  surveyReducer,
  type SurveyAction,
  type SurveyDraft,
} from '@/lib/survey'
import { DEFAULT_ROOM_TARGET, buildRoomTarget } from '@/lib/roomTargets'
import * as api from './api'
import { roomDesign, roomSaveProfile, roomSimulate } from './roomApiRoom'
import { surveyTargets } from './roomApiAdapt'
import type { CustomCurve, RoomTarget } from '@/types'

const CUSTOM_CURVE: CustomCurve = {
  points: [
    { hz: 100, db: 1 },
    { hz: 1000, db: -1 },
  ],
}

const customTarget: RoomTarget = { ...DEFAULT_ROOM_TARGET, custom: CUSTOM_CURVE }

const apply = (state: ReturnType<typeof createInitialState>, ...actions: SurveyAction[]) =>
  actions.reduce(surveyReducer, state)

afterEach(() => {
  vi.restoreAllMocks()
})

describe('setRoomTarget keeps the custom target name', () => {
  it('trims the name a custom target was saved under', () => {
    const next = apply(createInitialState(createDraft()), {
      type: 'setRoomTarget',
      target: customTarget,
      customName: '  Late night  ',
    })
    expect(next.draft.customTargetName).toBe('Late night')
  })

  it('clears the name for a target saved without one', () => {
    const next = apply(
      createInitialState(createDraft()),
      { type: 'setRoomTarget', target: customTarget, customName: '  Late night  ' },
      { type: 'setRoomTarget', target: customTarget },
    )
    expect(next.draft.customTargetName).toBeUndefined()
  })
})

/** Save the draft with a fresh analysis and return the targets its room keeps. */
async function targetsAfterSave(draft: SurveyDraft, profileId?: string) {
  const analysis = await roomSimulate('medium-room')
  const design = await roomDesign({
    analysisId: analysis.analysisId,
    target: { bassDb: 0, tiltDbAt20k: 0, trebleDb: 0 },
    roomTarget: draft.roomTarget,
  })
  const { profile } = await roomSaveProfile({
    name: 'Den',
    profileId,
    analysis,
    design,
    savedTargets: surveyTargets(draft),
  })
  const { correction } = await api.profileGet(profile.id)
  return { id: profile.id, targets: correction.mode === 'room' ? correction.savedTargets : [] }
}

describe('targets named in a survey', () => {
  it('sends the named custom target, and none without a name or a curve', () => {
    const draft = createDraft()
    expect(surveyTargets(draft)).toEqual([])
    expect(surveyTargets({ ...draft, roomTarget: customTarget })).toEqual([])
    expect(surveyTargets({ ...draft, customTargetName: 'Late night' })).toEqual([])
    expect(
      surveyTargets({ ...draft, customTargetName: 'Late night', roomTarget: customTarget }),
    ).toEqual([{ name: 'Late night', target: customTarget }])
  })

  it('joins the targets of the room in the save itself', async () => {
    const save = vi.spyOn(api, 'profileSave')
    const warm = buildRoomTarget('livingRoomWarm')
    const first = await targetsAfterSave({
      ...createDraft(),
      savedTargets: [{ name: 'Weekend', target: warm }],
    })
    expect(first.targets).toEqual([{ name: 'Weekend', target: warm }])

    const refined = await targetsAfterSave(
      { ...createDraft(), customTargetName: 'Late night', roomTarget: customTarget },
      first.id,
    )
    expect(refined.targets?.map((saved) => saved.name)).toEqual(['Weekend', 'Late night'])
    // One write per save: a second one could fail and lose the targets.
    expect(save).toHaveBeenCalledTimes(2)
  })
})
