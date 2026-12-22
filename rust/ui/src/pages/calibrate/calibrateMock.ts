/**
 * State for the Calibrate hub (S-CAL-HUB), read from what was actually saved:
 * the room profile and the survey draft. Nothing here is invented; with no
 * saved measurement the hub shows its "not measured yet" state.
 */
import {
  createDraft,
  formatAge,
  loadRoomProfile,
  loadSavedDraft,
  type SavedRoomProfile,
  type SurveyDraft,
} from '@/lib/survey'

export type HubStateTone = 'done' | 'partly' | 'empty' | 'stale' | 'draft'

export interface HubRoomModel {
  /** Null until a measurement has been saved. */
  profile: SavedRoomProfile | null
  ageLabel: string | null
  stale: boolean
}

export interface HubDraftModel {
  draft: SurveyDraft
  captured: number
  planned: number
  ageLabel: string
}

/** The room of an output, or the last one of all while no output is known. */
export function hubRoomModel(
  output: Parameters<typeof loadRoomProfile>[0],
  now = Date.now(),
): HubRoomModel {
  const profile = loadRoomProfile(output)
  return {
    profile,
    ageLabel: profile ? formatAge(profile.verifiedAt, now) : null,
    // No saved profile means the room still needs measuring.
    stale: profile ? profile.stale : true,
  }
}

/** The saved draft, or an empty one. Never fabricates captured points. */
export function mockDraft(now = Date.now()): HubDraftModel {
  const draft = loadSavedDraft() ?? createDraft()
  const captured = draft.points.filter((point) => point.captured).length
  return {
    draft,
    captured,
    planned: draft.points.length,
    ageLabel: formatAge(draft.updatedAt, now),
  }
}

export const HUB_IR_IMPORT = {
  note: 'Saves a normal correction profile that works live with Correction.',
} as const
