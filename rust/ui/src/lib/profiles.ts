export type ProfileKind = 'room' | 'headphone' | 'flat'

export interface MockProfile {
  id: string
  name: string
  meta: string
  kind: ProfileKind
}

export const MOCK_PROFILES: ReadonlyArray<MockProfile> = [
  { id: 'studio-room', name: 'Studio room', meta: 'Speaker & room · verified', kind: 'room' },
  {
    id: 'hd600',
    name: 'Headphones · My HD 600 (imported)',
    meta: 'Headphone · import only',
    kind: 'headphone',
  },
  { id: 'flat', name: 'Flat', meta: 'No correction', kind: 'flat' },
]

export const DEFAULT_PROFILE_ID = 'studio-room'

export function profileById(id: string): MockProfile {
  return MOCK_PROFILES.find((profile) => profile.id === id) ?? MOCK_PROFILES[0]
}
