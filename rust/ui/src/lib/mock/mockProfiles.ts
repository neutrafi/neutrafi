import { mockState } from './mockState'
import { profileSummary } from '../profiles'
import type { Profile, ProfileList } from '../../types'
import { mockError } from './index'

/** Test hook: put a file where the preview's profile import can read it. */
export function mockWriteProfileFile(path: string, text: string): void {
  mockState.mockProfileFiles.set(path, text)
}

/** The preview's version of the desktop profile file checks. */
export function readMockProfileFile(path: string): Profile {
  const text = mockState.mockProfileFiles.get(path)
  if (text === undefined)
    mockError('profile.import.invalid', 'Could not read the file: no such file.')
  let doc: Partial<Record<keyof Profile, unknown>>
  try {
    doc = JSON.parse(text) as typeof doc
  } catch {
    mockError('profile.import.invalid', 'This file is not a valid Neutrafi profile: invalid JSON.')
  }
  const version = doc.schemaVersion
  if (typeof version === 'number' && version > 1) {
    mockError(
      'profile.import.invalid',
      `This profile was saved by a newer version of Neutrafi (profile format ${version}; this version reads format 1). Update Neutrafi, then import it again.`,
    )
  }
  const named = (value: unknown) => typeof value === 'string' && value.trim() !== ''
  if (version !== 1 || doc.kind !== 'neutrafi.profile' || !named(doc.id) || !named(doc.name)) {
    mockError('profile.import.invalid', 'This file is not a valid Neutrafi profile.')
  }
  return doc as Profile
}

export function profileList(): ProfileList {
  const rows = mockState.profiles
    .map(profileSummary)
    .toSorted((left, right) =>
      left.name.localeCompare(right.name, undefined, { sensitivity: 'base' }),
    )
  return {
    profiles: rows,
    activeId: rows.some((row) => row.id === mockState.activeProfileId)
      ? mockState.activeProfileId
      : null,
  }
}

export function findProfile(id: string): Profile {
  const profile = mockState.profiles.find((candidate) => candidate.id === id)
  if (!profile) mockError('profile.not_found', `profile \`${id}\` not found`)
  return profile
}
