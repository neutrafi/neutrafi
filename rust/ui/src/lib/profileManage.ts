import type { Profile } from '../types'

const MAX_ID = 64

/** An id valid for the profile store (letters, digits, `-`, `_`; at most 64). */
export function uniqueProfileId(base: string, taken: ReadonlyArray<string>): string {
  const slug =
    base
      .toLowerCase()
      .replace(/[^a-z0-9_-]+/g, '-')
      .replace(/^-+|-+$/g, '') || 'profile'
  const used = new Set(taken)
  let candidate = slug.slice(0, MAX_ID)
  for (let n = 2; used.has(candidate); n += 1) {
    const suffix = `-${n}`
    candidate = `${slug.slice(0, MAX_ID - suffix.length)}${suffix}`
  }
  return candidate
}

/** A copy of `profile` under a new id and name. Never the active one. */
export function duplicateProfile(
  profile: Profile,
  takenIds: ReadonlyArray<string>,
  name: string = `${profile.name} copy`,
): Profile {
  const id = uniqueProfileId(`${profile.id}-copy`, takenIds)
  return { ...structuredClone(profile), id, name }
}

/**
 * An imported profile under an id the store does not use yet. Ids compare
 * without case because macOS file names ignore it.
 */
export function importedProfile(
  profile: Profile,
  takenIds: ReadonlyArray<string>,
  takenNames: ReadonlyArray<string> = [],
): Profile {
  const taken = takenIds.map((id) => id.toLowerCase())
  const names = new Set(takenNames.map((name) => name.trim().toLowerCase()))
  // Two rows with the same name cannot be told apart in the profile menu.
  let name = profile.name
  for (let n = 2; names.has(name.trim().toLowerCase()); n += 1) name = `${profile.name} (${n})`
  if (/^[A-Za-z0-9_-]{1,64}$/.test(profile.id) && !taken.includes(profile.id.toLowerCase())) {
    return { ...profile, name }
  }
  return { ...profile, id: uniqueProfileId(profile.id, taken), name }
}

/** Save-panel file name for an exported profile. */
export function profileFileName(name: string): string {
  return `${name.replace(/[/\\:]/g, '-').trim() || 'profile'}.json`
}

export function renameProfile(profile: Profile, name: string): Profile {
  return { ...profile, name: name.trim() }
}

/** Why a profile cannot be deleted, or null when it can. */
export function deleteBlockedReason(
  id: string,
  activeId: string | null,
  count: number,
): string | null {
  if (count <= 1) return 'The last profile cannot be deleted.'
  if (id === activeId) return 'Switch to another profile before deleting this one.'
  return null
}

/** An import or export the popover hands to the main window's profile manager. */
export type ProfileRequest = { action: 'import' } | { action: 'export'; id: string }

/** The path the popover opens the main window on, carrying the request. */
export function profileHandoffPath(request: ProfileRequest): string {
  return request.action === 'import'
    ? '/?profiles=import'
    : `/?profiles=export&id=${encodeURIComponent(request.id)}`
}

/** The request a handoff path carries, or null for any other path. */
export function profileRequestFromPath(path: string | undefined): ProfileRequest | null {
  if (!path) return null
  const params = new URL(path, 'http://localhost').searchParams
  const id = params.get('id')
  if (params.get('profiles') === 'import') return { action: 'import' }
  if (params.get('profiles') === 'export' && id) return { action: 'export', id }
  return null
}

/** Unsaved Target edits kept as a new profile named "My target" before another profile replaces them. */
export function keptTargetProfile(
  edited: Profile,
  rows: ReadonlyArray<{ id: string; name: string }>,
): Profile {
  const ids = rows.map((row) => row.id)
  return importedProfile(
    duplicateProfile(edited, ids, 'My target'),
    ids,
    rows.map((row) => row.name),
  )
}
