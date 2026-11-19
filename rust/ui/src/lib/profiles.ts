import { defaultSettings } from './eq'
import {
  DEFAULT_TARGET_VALUES,
  presetById,
  targetParams,
  targetShape,
  type TargetPresetId,
  type TargetValues,
} from './target'
import type {
  HeadphoneCorrection,
  Profile,
  ProfileKind,
  ProfileSummary,
  ProfileTargetPreset,
} from '../types'

export const DEFAULT_PROFILE_ID = 'studio-room'

export const FALLBACK_PROFILE_SUMMARIES: ReadonlyArray<ProfileSummary> = [
  { id: 'studio-room', name: 'Studio room', meta: 'Speaker & room', kind: 'room' },
  { id: 'flat', name: 'Flat', meta: 'No correction', kind: 'flat' },
]

const PROFILE_PRESET_BY_ID: Record<TargetPresetId, ProfileTargetPreset> = {
  preference: 'preference',
  flat: 'flat',
  'gentle-tilt': 'gentleTilt',
  'bass-forward': 'bassForward',
}

const TARGET_ID_BY_PROFILE_PRESET: Record<ProfileTargetPreset, TargetPresetId> = {
  preference: 'preference',
  flat: 'flat',
  gentleTilt: 'gentle-tilt',
  bassForward: 'bass-forward',
}

function baseProfile(
  id: string,
  name: string,
  presetId: TargetPresetId,
  values: TargetValues,
): Profile {
  return {
    schemaVersion: 1,
    kind: 'neutrafi.profile',
    id,
    name,
    output: {
      platform: 'any',
      deviceUid: 'any',
      sampleRate: 48000,
      channelMap: ['L', 'R'],
    },
    correction: { mode: 'none' },
    tone: {
      target: {
        preset: PROFILE_PRESET_BY_ID[presetId],
        params: targetParams(values),
        shape: targetShape(values),
      },
      userEq: defaultSettings(),
    },
    safety: {
      headroomDb: presetId === 'flat' ? 0 : 3,
      autoGain: true,
      limiterCeilingDbfs: -0.3,
    },
    latencyMode: 'zeroLatency',
    provenance: [],
  }
}

/** Starter documents used on a fresh install and by the browser mock. */
export function seedProfiles(): Profile[] {
  const studio = baseProfile(
    'studio-room',
    'Studio room',
    'preference',
    presetById('preference').values,
  )
  // A small demonstration correction keeps the browser mock on the same
  // signal path as the desktop app: correction bands live on the dedicated
  // Correction stage, never in tone.userEq.
  studio.correction = {
    mode: 'room',
    profileId: 'room-studio-room',
    path: 'room/room-studio-room/profile.json',
    sha256: '0'.repeat(64),
    bands: [
      {
        enabled: true,
        kind: 'peaking',
        frequencyHz: 80,
        gainDb: -3,
        q: 4,
        channel: 'both',
      },
      {
        enabled: true,
        kind: 'peaking',
        frequencyHz: 180,
        gainDb: 2,
        q: 3,
        channel: 'both',
      },
    ],
    preampDb: -2,
  }
  return [studio, baseProfile('flat', 'Flat', 'flat', presetById('flat').values)]
}

export function targetPresetIdFromProfile(profile: Profile): TargetPresetId {
  return TARGET_ID_BY_PROFILE_PRESET[profile.tone.target.preset] ?? 'preference'
}

export function targetValuesFromProfile(profile: Profile): TargetValues {
  const presetId = targetPresetIdFromProfile(profile)
  const preset = presetById(presetId)
  const params = profile.tone.target.params
  const shape = profile.tone.target.shape
  return {
    bassDb: params?.bassDb ?? preset.values.bassDb,
    tiltDb: params?.tiltDbAt20k ?? preset.values.tiltDb,
    trebleDb: params?.trebleDb ?? preset.values.trebleDb,
    earGainDb: shape?.earGainDb ?? preset.values.earGainDb,
  }
}

export function profileSummary(profile: Profile): ProfileSummary {
  const kind: ProfileKind =
    profile.correction.mode === 'headphone'
      ? 'headphone'
      : profile.correction.mode === 'room'
        ? 'room'
        : targetPresetIdFromProfile(profile) === 'flat'
          ? 'flat'
          : 'room'
  const meta =
    kind === 'headphone'
      ? 'Headphone · import only'
      : kind === 'flat'
        ? 'No correction'
        : 'Speaker & room'
  return { id: profile.id, name: profile.name, kind, meta }
}

/** Replace the profile's tone target with the current slider values. */
export function applyTargetValues(
  profile: Profile,
  presetId: TargetPresetId,
  values: TargetValues,
): Profile {
  return {
    ...profile,
    tone: {
      ...profile.tone,
      target: {
        preset: PROFILE_PRESET_BY_ID[presetId],
        params: targetParams(values),
        shape: targetShape(values),
      },
    },
  }
}

export function suggestedCorrectionHeadroom(correction: HeadphoneCorrection): number {
  let maxBoost = 0
  for (const band of correction.bands) {
    if (band.enabled && ['peaking', 'lowShelf', 'highShelf'].includes(band.kind)) {
      maxBoost = Math.max(maxBoost, band.gainDb)
    }
  }
  for (const point of correction.points) {
    maxBoost = Math.max(maxBoost, point.db)
  }
  return Math.min(24, Math.max(0, maxBoost))
}

export function makeHeadphoneProfile(
  correction: HeadphoneCorrection,
  now: Date = new Date(),
): Profile {
  const values = { ...DEFAULT_TARGET_VALUES }
  return {
    schemaVersion: 1,
    kind: 'neutrafi.profile',
    id: `headphone-${correction.fileSha256.slice(0, 12)}`,
    name: `Headphones · ${correction.modelName}`,
    output: {
      platform: 'any',
      deviceUid: 'any',
      sampleRate: 48000,
      channelMap: ['L', 'R'],
    },
    correction: { mode: 'headphone', ...correction },
    tone: {
      target: {
        preset: PROFILE_PRESET_BY_ID.preference,
        params: targetParams(values),
        shape: targetShape(values),
      },
      userEq: defaultSettings(),
    },
    safety: {
      headroomDb: Math.min(24, Math.max(3, suggestedCorrectionHeadroom(correction))),
      autoGain: true,
      limiterCeilingDbfs: -0.3,
    },
    latencyMode: 'zeroLatency',
    provenance: [
      {
        source: correction.source,
        licence: 'user-supplied; source terms apply',
        retrievedAt: now.toISOString(),
        sha256: correction.fileSha256,
      },
    ],
  }
}
