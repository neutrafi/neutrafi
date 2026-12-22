import { beforeEach, describe, expect, it } from 'vitest'
import { saveRefineRecord } from '@/lib/survey'
import { releaseRefine } from '@/lib/capturePersistence'
import { createDraft } from './draft'
import { findRoomProfile, loadRoomProfile, saveRoomProfile } from './storage'
import type { SavedRoomProfile } from './types'

function room(profileId: string, output?: string): SavedRoomProfile {
  return {
    version: 1,
    name: profileId,
    points: 7,
    activePoints: 7,
    verifiedAt: 100,
    rmsDb: 2,
    rt60S: null,
    latencyMs: null,
    safetyGainDb: null,
    stale: false,
    profileId,
    output,
  }
}

const roomOf = (id: string, correction: string | null) =>
  loadRoomProfile({ id, correction })?.profileId

describe('saved rooms of several outputs', () => {
  beforeEach(() => window.localStorage.clear())

  it('gives each output the room its correction comes from', () => {
    saveRoomProfile(room('room-desk', 'monitors'))
    saveRoomProfile(room('room-tv', 'speakers'))
    expect(roomOf('monitors', 'room-desk')).toBe('room-desk')
    expect(roomOf('speakers', 'room-tv')).toBe('room-tv')
    // Any output can use the room of another one.
    expect(roomOf('speakers', 'room-desk')).toBe('room-desk')
    expect(loadRoomProfile()?.profileId).toBe('room-tv')
  })

  it('falls back to the last room measured on the output, never to another output', () => {
    saveRoomProfile(room('room-desk', 'monitors'))
    expect(roomOf('monitors', null)).toBe('room-desk')
    expect(roomOf('speakers', null)).toBeUndefined()
  })

  it('updates one room and leaves the others', () => {
    saveRoomProfile(room('room-desk', 'monitors'))
    saveRoomProfile(room('room-tv', 'speakers'))
    saveRoomProfile({ ...room('room-desk', 'monitors'), stale: true })
    expect(findRoomProfile('room-desk')?.stale).toBe(true)
    expect(findRoomProfile('room-tv')?.stale).toBe(false)
  })

  it('reads the single room an older version kept, on any output', () => {
    window.localStorage.setItem('neutrafi.survey.room-profile.v1', JSON.stringify(room('room-old')))
    expect(roomOf('speakers', null)).toBe('room-old')
    saveRoomProfile(room('room-tv', 'speakers'))
    expect(findRoomProfile('room-old')).not.toBeNull()
  })

  it('forgets the room of a deleted profile', async () => {
    saveRoomProfile(room('room-desk', 'monitors'))
    saveRefineRecord('room-desk', { draft: createDraft() })
    await releaseRefine('room-desk')
    expect(roomOf('monitors', null)).toBeUndefined()
  })
})
