/**
 * Mock state for the Calibrate hub (S-CAL-HUB).
 *
 * The hub shows every designed state — done, partly set up, not set up and the
 * stale "room changed" warning — so reviewers can see them without waiting for
 * the real profile store. Saved survey results replace the room/verify rows.
 */
import {
  createDraft,
  formatAge,
  loadRoomProfile,
  loadSavedDraft,
  wasDraftCleared,
  type SavedRoomProfile,
  type SurveyDraft,
} from '@/lib/survey'
import { parseMicCalibration } from '@/lib/micFile'

export type HubStateTone = 'done' | 'partly' | 'empty' | 'stale' | 'draft'

export interface HubRoomModel {
  profile: SavedRoomProfile
  ageLabel: string
  stale: boolean
}

export interface HubMicrophoneModel {
  model: string
  serial: string | null
  orientation: number | null
  range: string
  defaultName: string
  usedBy: number
}

export interface HubDraftModel {
  draft: SurveyDraft
  captured: number
  budget: number
  ageLabel: string
}

const DEFAULT_ROOM: SavedRoomProfile = {
  version: 1,
  name: 'Studio room',
  points: 5,
  activePoints: 4,
  verifiedAt: Date.now() - 41 * 24 * 60 * 60 * 1000,
  rmsDb: 1.4,
  rt60S: 0.31,
  latencyMs: 2.1,
  safetyGainDb: -4.5,
  // The default hub shows the designed "room changed" stale state.
  stale: true,
}

const CALIBRATION_HEADER = `# UMIK-1 serial 7012345, 0 degrees
# Sensitivity: -38.0 dB
20 -0.42
50 -0.28
100 -0.11
200 0.04
500 0.12
1000 0.00
2000 -0.16
5000 -0.34
10000 -0.58
20000 -1.02`

export function defaultMicrophone(): HubMicrophoneModel {
  const parsed = parseMicCalibration(CALIBRATION_HEADER, 'umik-1_0deg.txt')
  if (!parsed.ok) {
    return {
      model: 'UMIK-1',
      serial: '7012345',
      orientation: 0,
      range: '10 Hz – 20 kHz',
      defaultName: 'UMIK-1',
      usedBy: 2,
    }
  }
  return {
    model: parsed.calibration.model,
    serial: parsed.calibration.serial,
    orientation: parsed.calibration.orientation,
    range: parsed.calibration.rangeLabel,
    defaultName: parsed.calibration.model,
    usedBy: 2,
  }
}

export function hubRoomModel(now = Date.now()): HubRoomModel {
  const stored = loadRoomProfile()
  const profile = stored ?? DEFAULT_ROOM
  return {
    profile,
    ageLabel: formatAge(profile.verifiedAt, now),
    stale: profile.stale,
  }
}

export function mockDraft(now = Date.now()): HubDraftModel {
  const saved = loadSavedDraft()
  const cleared = !saved && wasDraftCleared()
  const draft =
    saved ??
    (cleared
      ? createDraft()
      : (() => {
          const base = createDraft()
          const captured = base.points.map((point, index) => ({
            ...point,
            captured: index < 5,
            active: index !== 3,
          }))
          return { ...base, points: captured, updatedAt: now - 2 * 60 * 60 * 1000 }
        })())
  const captured = draft.points.filter((point) => point.captured).length
  const budget = draft.points.length
  return {
    draft,
    captured,
    budget,
    ageLabel: formatAge(draft.updatedAt, now),
  }
}

export const HUB_HEADPHONES = {
  count: 2,
  names: 'HD 600 · DT 770 Pro',
  lastUsed: 'Last used yesterday · safety gain −3.2 dB',
} as const

export const HUB_IR_IMPORT = {
  last: 'studio.ir.wav · 12 Mar · mono 48 kHz',
  note: 'Live convolution needs the FIR engine (R2).',
} as const
