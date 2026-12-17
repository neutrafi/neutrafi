import { afterEach, describe, expect, it, vi } from 'vitest'
import { createDraft, createInitialState, surveyReducer, type SurveyAction } from '@/lib/survey'
import { DEFAULT_ROOM_TARGET, buildRoomTarget } from '@/lib/roomTargets'
import * as api from './api'
import { defaultSettings } from './eq'
import { keepSurveyCustomTarget } from './roomApi'
import type { CustomCurve, Profile, RoomTarget } from '@/types'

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

function roomProfile(): Profile {
  return {
    schemaVersion: 1,
    kind: 'neutrafi.profile',
    id: 'studio-room',
    name: 'Living room',
    output: { platform: 'any', deviceUid: 'any', sampleRate: 48000, channelMap: ['L', 'R'] },
    correction: {
      mode: 'room',
      profileId: 'studio-room',
      path: 'room/studio-room/profile.json',
      sha256: 'a'.repeat(64),
      savedTargets: [],
    },
    tone: { target: { preset: 'preference' }, userEq: defaultSettings() },
    safety: { headroomDb: 3, autoGain: true, limiterCeilingDbfs: -0.3 },
    latencyMode: 'zeroLatency',
    provenance: [],
  }
}

function draftWith(patch: Partial<ReturnType<typeof createDraft>>): ReturnType<typeof createDraft> {
  return { ...createDraft(), ...patch }
}

describe('keepSurveyCustomTarget', () => {
  it('adds the named custom target to the saved room profile', async () => {
    const saved = vi
      .spyOn(api, 'profileSave')
      .mockImplementation(async (profile: Profile) => profile)
    const profile = await keepSurveyCustomTarget(
      roomProfile(),
      draftWith({ customTargetName: 'Late night', roomTarget: customTarget }),
    )
    expect(saved).toHaveBeenCalledTimes(1)
    expect(profile.correction.mode).toBe('room')
    expect(profile.correction.mode === 'room' ? profile.correction.savedTargets : []).toEqual([
      { name: 'Late night', target: customTarget },
    ])
  })

  it('keeps the profile untouched without a name', async () => {
    const saved = vi.spyOn(api, 'profileSave')
    const profile = roomProfile()
    const next = await keepSurveyCustomTarget(profile, draftWith({ roomTarget: customTarget }))
    expect(next).toBe(profile)
    expect(saved).not.toHaveBeenCalled()
  })

  it('keeps the profile untouched without a custom curve', async () => {
    const saved = vi.spyOn(api, 'profileSave')
    const profile = roomProfile()
    const next = await keepSurveyCustomTarget(
      profile,
      draftWith({ customTargetName: 'Late night', roomTarget: DEFAULT_ROOM_TARGET }),
    )
    expect(next).toBe(profile)
    expect(saved).not.toHaveBeenCalled()
  })
})

describe('draft saved targets', () => {
  it('writes named targets from the draft into the new room profile', async () => {
    const saved = vi
      .spyOn(api, 'profileSave')
      .mockImplementation(async (profile: Profile) => profile)
    const warm = buildRoomTarget('livingRoomWarm')
    const profile = await keepSurveyCustomTarget(
      roomProfile(),
      draftWith({ savedTargets: [{ name: 'Weekend', target: warm }] }),
    )
    expect(saved).toHaveBeenCalledTimes(1)
    expect(profile.correction.mode === 'room' ? profile.correction.savedTargets : []).toEqual([
      { name: 'Weekend', target: warm },
    ])
  })
})
