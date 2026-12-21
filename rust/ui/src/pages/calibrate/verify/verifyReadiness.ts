import type { RefineRecord, SavedRoomProfile } from '@/lib/survey'
import { ROOM_MEASUREMENT_UNAVAILABLE } from '@/lib/measureApi'

export type VerifyBlockCode =
  | 'no-profile'
  | 'demo'
  | 'unavailable'
  | 'no-record'
  | 'no-design'

export interface VerifyBlock {
  code: VerifyBlockCode
  reason: string
}

export const NO_DESIGN_INPUT_REASON =
  'This saved room has no stored design input to check. Measure the room again.'

/**
 * Why this saved room cannot be checked at the seat, or null when it can.
 * Older, imported and discarded profiles have no kept survey to compare.
 */
export function verifyBlockReason(
  profile: SavedRoomProfile | null,
  record: RefineRecord | null,
  measurementAvailable: boolean,
): VerifyBlock | null {
  if (!profile) {
    return { code: 'no-profile', reason: 'No room is measured yet. Measure your room first.' }
  }
  if (profile.name === 'Demo room (simulated)') {
    return {
      code: 'demo',
      reason: 'The demo room has no seat to check. Measure a real room to verify it.',
    }
  }
  if (!measurementAvailable) {
    return { code: 'unavailable', reason: ROOM_MEASUREMENT_UNAVAILABLE }
  }
  if (!profile.profileId || !record) {
    return {
      code: 'no-record',
      reason: 'This saved room has no measurement to check. Measure the room again.',
    }
  }
  return null
}
