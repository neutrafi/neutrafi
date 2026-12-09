import { migrateDraft } from './draft'
import type { SavedRoomProfile, SurveyDraft } from './types'

export const DRAFT_STORAGE_KEY = 'neutrafi.survey.draft.v1'
const PROFILE_STORAGE_KEY = 'neutrafi.survey.room-profile.v1'
const DRAFT_CLEARED_KEY = 'neutrafi.survey.draft-cleared.v1'
function readJson<T>(key: string): T | null {
  if (typeof window === 'undefined') return null
  try {
    const raw = window.localStorage.getItem(key)
    return raw ? (JSON.parse(raw) as T) : null
  } catch {
    return null
  }
}

export function writeJson(key: string, value: unknown): void {
  if (typeof window === 'undefined') return
  try {
    window.localStorage.setItem(key, JSON.stringify(value))
  } catch {
    /* a disabled store never breaks the survey */
  }
}

/** The saved draft brought to the current version, or null when none can resume. */
export function loadSavedDraft(): SurveyDraft | null {
  return migrateDraft(readJson<unknown>(DRAFT_STORAGE_KEY))
}

/** True when a draft is saved but it is too old to resume; the hub offers a restart. */
export function hasUnresumableDraft(): boolean {
  const raw = readJson<unknown>(DRAFT_STORAGE_KEY)
  return raw !== null && migrateDraft(raw) === null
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

/** True when the user finished or discarded the last measurement. */
export function wasDraftCleared(): boolean {
  if (typeof window === 'undefined') return false
  try {
    return window.localStorage.getItem(DRAFT_CLEARED_KEY) === '1'
  } catch {
    return false
  }
}

export function loadRoomProfile(): SavedRoomProfile | null {
  const profile = readJson<SavedRoomProfile>(PROFILE_STORAGE_KEY)
  return profile?.version === 1 ? profile : null
}

export function saveRoomProfile(profile: SavedRoomProfile): void {
  writeJson(PROFILE_STORAGE_KEY, profile)
}

export function clearRoomProfile(): void {
  if (typeof window === 'undefined') return
  try {
    window.localStorage.removeItem(PROFILE_STORAGE_KEY)
  } catch {
    /* ignore */
  }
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
