import type { RoomTarget } from '@/types'
import { readDraft } from './draft'
import type { SavedRoomProfile, SurveyDraft } from './types'

export const DRAFT_STORAGE_KEY = 'neutrafi.survey.draft.v1'
const ROOMS_STORAGE_KEY = 'neutrafi.survey.rooms.v1'
const DRAFT_CLEARED_KEY = 'neutrafi.survey.draft-cleared.v1'
const REFINE_STORAGE_KEY = 'neutrafi.survey.refine.v1'
function readJson<T>(key: string): T | null {
  if (typeof window === 'undefined') return null
  try {
    const raw = window.localStorage.getItem(key)
    return raw ? (JSON.parse(raw) as T) : null
  } catch {
    return null
  }
}

/** Returns false when the write failed, so a save is never reported as done when it was not. */
export function writeJson(key: string, value: unknown): boolean {
  if (typeof window === 'undefined') return true
  try {
    window.localStorage.setItem(key, JSON.stringify(value))
    return true
  } catch {
    // A disabled or full store must not break the survey; the caller shows the failed save.
    return false
  }
}

/** The saved draft, or null when none can resume. */
export function loadSavedDraft(): SurveyDraft | null {
  return readDraft(readJson<unknown>(DRAFT_STORAGE_KEY))
}

/** True when a draft is saved but it cannot resume; the hub offers a restart. */
export function hasUnresumableDraft(): boolean {
  const raw = readJson<unknown>(DRAFT_STORAGE_KEY)
  return raw !== null && readDraft(raw) === null
}

/** The id of the saved draft, even one that cannot resume, so its recordings can be freed. */
export function savedDraftId(): string | null {
  const raw = readJson<{ id?: unknown }>(DRAFT_STORAGE_KEY)
  return typeof raw?.id === 'string' ? raw.id : null
}

export function clearSavedDraft(): void {
  if (typeof window === 'undefined') return
  try {
    window.localStorage.removeItem(DRAFT_STORAGE_KEY)
    window.localStorage.setItem(DRAFT_CLEARED_KEY, '1')
  } catch {
    /* ignore */
  }
}

/** A finished survey kept so Refine can add spots to the profile it saved. */
export interface RefineRecord {
  draft: SurveyDraft
  /** Where the seat was measured; it places the rings only. */
  seatAnchor?: { xM: number; yM: number } | null
  /**
   * The room's target when a refine was left with its draft kept. Without it
   * the room had the target of the draft.
   */
  roomTarget?: RoomTarget
}

function readRefineRecords(): Record<string, RefineRecord> {
  const records = readJson<Record<string, RefineRecord>>(REFINE_STORAGE_KEY)
  return records && typeof records === 'object' ? records : {}
}

/** The refine record of a saved room profile, or null when it has none. */
export function loadRefineRecord(profileId: string): RefineRecord | null {
  const record = readRefineRecords()[profileId]
  const draft = readDraft(record?.draft)
  if (!draft) return null
  return { draft, seatAnchor: record.seatAnchor ?? null, roomTarget: record.roomTarget }
}

/** Keep `record` for `profileId`; returns the record it replaced, whose captures can be freed. */
export function saveRefineRecord(profileId: string, record: RefineRecord): RefineRecord | null {
  const records = readRefineRecords()
  const previous = records[profileId] ?? null
  writeJson(REFINE_STORAGE_KEY, { ...records, [profileId]: record })
  return previous
}

/** True when a saved room uses the recordings of this survey, so nothing may free them. */
export function isKeptForRefine(surveyId: string): boolean {
  return Object.values(readRefineRecords()).some((record) => record?.draft?.id === surveyId)
}

/** Forget the refine record of `profileId`; returns it so its captures can be freed. */
export function removeRefineRecord(profileId: string): RefineRecord | null {
  const records = readRefineRecords()
  const previous = records[profileId] ?? null
  if (!previous) return null
  delete records[profileId]
  writeJson(REFINE_STORAGE_KEY, records)
  return previous
}

/** Every saved room, the one saved or checked last first. */
function loadRoomProfiles(): SavedRoomProfile[] {
  const rooms = readJson<unknown>(ROOMS_STORAGE_KEY)
  if (!Array.isArray(rooms)) return []
  return (rooms as (SavedRoomProfile | null)[]).filter(
    (room): room is SavedRoomProfile => room?.version === 1,
  )
}

/** The saved room of a profile. */
export function findRoomProfile(profileId: string): SavedRoomProfile | null {
  return loadRoomProfiles().find((room) => room.profileId === profileId) ?? null
}

/**
 * The room of an output: the one its correction comes from, or else the last
 * one measured on it. Without an output the last room of all.
 */
export function loadRoomProfile(
  output?: { id?: string; correction: string | null } | null,
): SavedRoomProfile | null {
  const rooms = loadRoomProfiles()
  if (!output) return rooms[0] ?? null
  return (
    rooms.find((room) => room.profileId && room.profileId === output.correction) ??
    rooms.find((room) => room.output === undefined || room.output === output.id) ??
    null
  )
}

export function saveRoomProfile(profile: SavedRoomProfile): void {
  const others = loadRoomProfiles().filter((room) => room.profileId !== profile.profileId)
  writeJson(ROOMS_STORAGE_KEY, [profile, ...others])
}

/** Forget the room of a deleted profile. */
export function removeRoomProfile(profileId: string): void {
  if (!findRoomProfile(profileId)) return
  writeJson(
    ROOMS_STORAGE_KEY,
    loadRoomProfiles().filter((room) => room.profileId !== profileId),
  )
}

export function formatAge(timestamp: number, now = Date.now()): string {
  const seconds = Math.max(0, Math.round((now - timestamp) / 1000))
  if (seconds < 60) return 'just now'
  const minutes = Math.round(seconds / 60)
  if (minutes < 60) return `${minutes} min ago`
  const hours = Math.round(minutes / 60)
  if (hours < 36) return `${hours} h ago`
  const days = Math.round(hours / 24)
  return `${days} days ago`
}
