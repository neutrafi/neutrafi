import { act, fireEvent, render, screen, waitFor } from '@testing-library/react'
import { beforeEach, describe, expect, it, vi } from 'vitest'
import * as api from '@/lib/api'
import type { Profile, ProfileSummary } from '@/types'
import { ProfileChip } from './ProfileChip'

vi.mock('@/lib/api', async (importOriginal) => ({
  ...(await importOriginal()),
  profileGet: vi.fn(),
}))

const roomSummary: ProfileSummary = {
  id: 'room-living-room',
  name: 'Living room',
  kind: 'room',
  meta: 'Speaker & room',
}

const headphoneSummary: ProfileSummary = {
  id: 'hp-1',
  name: 'Headphones · HD 650',
  kind: 'headphone',
  meta: 'Headphone · import only',
}

function roomProfile(retrievedAt: string): Profile {
  return {
    schemaVersion: 1,
    kind: 'neutrafi.profile',
    id: 'room-living-room',
    name: 'Living room',
    output: { platform: 'any', deviceUid: 'any', sampleRate: 48000, channelMap: ['L', 'R'] },
    correction: {
      mode: 'room',
      profileId: 'room-living-room',
      path: 'room/room-living-room/profile.json',
      sha256: 'a'.repeat(64),
    },
    eq: { target: { preset: 'preference' } },
    safety: { headroomDb: 3, autoGain: true, limiterCeilingDbfs: -0.3 },
    latencyMode: 'zeroLatency',
    provenance: [
      {
        source: 'room/room-living-room/profile.json',
        licence: 'user-supplied measurement; source terms apply',
        retrievedAt,
        sha256: 'a'.repeat(64),
      },
    ],
  }
}

const headphoneProfile: Profile = {
  ...roomProfile(new Date().toISOString()),
  id: 'hp-1',
  name: 'Headphones · HD 650',
  correction: {
    mode: 'headphone',
    modelName: 'HD 650',
    source: 'autoeq',
    fileSha256: 'b'.repeat(64),
    kind: 'parametric',
    bands: [],
    points: [],
    preampDb: 0,
  },
}

describe('ProfileChip', () => {
  beforeEach(() => {
    vi.mocked(api.profileGet).mockReset()
  })

  it('shows the age of a room measurement', async () => {
    vi.mocked(api.profileGet).mockResolvedValue(roomProfile(new Date().toISOString()))
    render(<ProfileChip activeId="room-living-room" profiles={[roomSummary]} onSelect={() => {}} />)
    expect(await screen.findByText('Measured today')).toBeInTheDocument()
  })

  it('shows no age for a headphone profile', async () => {
    vi.mocked(api.profileGet).mockResolvedValue(headphoneProfile)
    render(<ProfileChip activeId="hp-1" profiles={[headphoneSummary]} onSelect={() => {}} />)
    await waitFor(() => expect(api.profileGet).toHaveBeenCalledWith('hp-1'))
    await act(async () => {})
    expect(screen.queryByText(/Measured/)).toBeNull()
    expect(screen.getByText('Headphones · HD 650')).toBeInTheDocument()
  })

  it('opens the menu on its first item and moves with the arrow keys', async () => {
    vi.mocked(api.profileGet).mockResolvedValue(headphoneProfile)
    render(
      <ProfileChip
        activeId="hp-1"
        profiles={[headphoneSummary, roomSummary]}
        onSelect={() => {}}
      />,
    )
    fireEvent.click(screen.getByTestId('profile-chip'))
    const [first, second] = screen.getAllByRole('menuitemradio')
    expect(first).toHaveFocus()
    fireEvent.keyDown(first, { key: 'ArrowDown' })
    expect(second).toHaveFocus()
    fireEvent.keyDown(second, { key: 'End' })
    expect(screen.getByRole('menuitem', { name: 'Manage profiles…' })).toHaveFocus()
    await act(async () => {})
  })
})
