import { render, screen, waitFor } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import type { ComponentProps } from 'react'
import { beforeEach, describe, expect, it, vi } from 'vitest'
import { SoundPage } from './SoundPage'
import { AppearanceProvider } from '@/components/AppearanceProvider'
import { CorrectionProvider } from '@/hooks/useCorrection'
import * as api from '@/lib/api'
import * as roomApi from '@/lib/roomApi'
import { seedProfiles } from '@/lib/profiles'
import { DEFAULT_ROOM_TARGET } from '@/lib/roomTargets'
import { DEFAULT_TARGET_VALUES } from '@/lib/target'
import type { Profile } from '@/types'

vi.mock('@/lib/api', async (importOriginal) => ({
  ...(await importOriginal<typeof import('@/lib/api')>()),
  profileSave: vi.fn(),
}))

vi.mock('@/lib/roomApi', async (importOriginal) => ({
  ...(await importOriginal<typeof import('@/lib/roomApi')>()),
  roomTargetCatalog: vi.fn(),
  roomRedesign: vi.fn(),
  roomApplyTarget: vi.fn(),
}))

const catalog: roomApi.RoomCurveInfo[] = [
  ['livingRoomWarm', 'Living-room warm', 'research', true],
  ['studioFlat', 'Studio flat', 'standards', false],
].map(([id, name, group, isDefault]) => ({
  id: id as string,
  name: name as string,
  group: group as roomApi.RoomCurveGroup,
  description: '',
  evidence: '',
  bestFor: '',
  watchOut: '',
  pro: false,
  default: isDefault as boolean,
}))

const roomProfile = (): Profile => seedProfiles()[0]

function renderPage(profile: Profile, onRoomProfile = vi.fn()) {
  const props = {
    view: 'target',
    onViewChange: vi.fn(),
    targetPreset: 'preference',
    targetValues: DEFAULT_TARGET_VALUES,
    targetPoints: [],
    onTargetPreset: vi.fn(),
    onTargetValues: vi.fn(),
    activeProfile: profile,
    onRoomProfile,
  } as unknown as ComponentProps<typeof SoundPage>
  render(
    <AppearanceProvider>
      <CorrectionProvider enabled onEnabledChange={() => {}}>
        <SoundPage {...props} />
      </CorrectionProvider>
    </AppearanceProvider>,
  )
  return onRoomProfile
}

beforeEach(() => {
  vi.mocked(roomApi.roomTargetCatalog).mockResolvedValue(catalog)
  vi.mocked(roomApi.roomRedesign).mockImplementation(
    async (_id, roomTarget) =>
      ({
        measured: [{ hz: 100, db: 3 }],
        corrected: [{ hz: 100, db: 1 }],
        target: [],
        roomTarget,
      }) as unknown as roomApi.RoomDesignResult,
  )
})

describe('SoundPage room target', () => {
  it('previews a card with roomRedesign and applies it with roomApplyTarget', async () => {
    const profile = roomProfile()
    const applied = { ...profile }
    vi.mocked(roomApi.roomApplyTarget).mockResolvedValue(applied)
    const onRoomProfile = renderPage(profile)

    await userEvent.click(await screen.findByRole('button', { name: /Studio flat/ }))
    await waitFor(() =>
      expect(roomApi.roomRedesign).toHaveBeenLastCalledWith(
        profile.id,
        expect.objectContaining({ preset: 'studioFlat' }),
      ),
    )
    expect(screen.getByText('Previewing · not applied')).toBeInTheDocument()

    await userEvent.click(screen.getByRole('button', { name: 'Apply' }))
    expect(roomApi.roomApplyTarget).toHaveBeenCalledWith(
      profile.id,
      expect.objectContaining({ preset: 'studioFlat' }),
    )
    await waitFor(() => expect(onRoomProfile).toHaveBeenCalledWith(applied))
  })

  it('offers no targets for a finished correction', async () => {
    vi.mocked(roomApi.roomRedesign).mockClear()
    const profile = roomProfile()
    if (profile.correction.mode === 'room') delete profile.correction.target
    renderPage(profile)
    expect(screen.getByTestId('room-target-finished')).toHaveTextContent('finished correction')
    expect(screen.queryByRole('button', { name: /Studio flat/ })).not.toBeInTheDocument()
    expect(roomApi.roomRedesign).not.toHaveBeenCalled()
  })

  it('saves the current target by name into savedTargets', async () => {
    const profile = roomProfile()
    vi.mocked(api.profileSave).mockImplementation(async (saved) => saved)
    const onRoomProfile = renderPage(profile)

    await userEvent.click(await screen.findByRole('button', { name: 'Save as…' }))
    await userEvent.type(screen.getByRole('textbox', { name: 'Target name' }), 'Movie night')
    await userEvent.click(screen.getByRole('button', { name: 'Save target' }))

    await waitFor(() => expect(onRoomProfile).toHaveBeenCalled())
    const saved = vi.mocked(api.profileSave).mock.calls[0][0]
    expect(saved.correction.mode === 'room' && saved.correction.savedTargets).toEqual([
      { name: 'Movie night', target: DEFAULT_ROOM_TARGET },
    ])
  })

  it('deletes the chosen saved target after a question', async () => {
    const profile = roomProfile()
    const flat = { ...DEFAULT_ROOM_TARGET, preset: 'studioFlat' as const }
    if (profile.correction.mode === 'room') {
      profile.correction.savedTargets = [
        { name: 'Movie night', target: flat },
        { name: 'Relaxed', target: { ...flat, dialogue: true } },
      ]
    }
    vi.mocked(api.profileSave).mockReset()
    vi.mocked(api.profileSave).mockImplementation(async (saved) => saved)
    const onRoomProfile = renderPage(profile)
    expect(screen.queryByRole('button', { name: 'Delete…' })).not.toBeInTheDocument()
    await userEvent.click(await screen.findByRole('button', { name: 'Movie night' }))
    await userEvent.click(screen.getByRole('button', { name: 'Delete…' }))
    expect(screen.getByText('Delete “Movie night” from this room?')).toBeInTheDocument()
    expect(api.profileSave).not.toHaveBeenCalled()
    await userEvent.click(screen.getByRole('button', { name: 'Delete' }))

    await waitFor(() => expect(onRoomProfile).toHaveBeenCalled())
    const saved = vi.mocked(api.profileSave).mock.calls[0][0]
    expect(
      saved.correction.mode === 'room' && saved.correction.savedTargets?.map(({ name }) => name),
    ).toEqual(['Relaxed'])
  })

  it('refuses a seventeenth saved target', async () => {
    const profile = roomProfile()
    if (profile.correction.mode === 'room') {
      profile.correction.savedTargets = Array.from({ length: 16 }, (_, index) => ({
        name: `Target ${index}`,
        target: DEFAULT_ROOM_TARGET,
      }))
    }
    renderPage(profile)
    expect(await screen.findByRole('button', { name: 'Save as…' })).toBeDisabled()
  })

  it('keeps the headphone target view for profiles without room correction', () => {
    renderPage(seedProfiles()[1])
    expect(screen.queryByTestId('room-target-section')).toBeNull()
    expect(screen.getByRole('group', { name: 'Target presets' })).toBeInTheDocument()
  })
})
