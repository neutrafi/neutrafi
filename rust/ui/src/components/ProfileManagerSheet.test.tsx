import { render, screen, waitFor, within } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { open, save } from '@tauri-apps/plugin-dialog'
import { ProfileManagerSheet } from '@/components/ProfileManagerSheet'
import * as api from '@/lib/api'
import { mockWriteProfileFile, resetMockBackend } from '@/lib/mock'
import * as outputsApi from '@/lib/outputsApi'
import { importedProfile, profileFileName, profileRequestFromPath } from '@/lib/profileManage'
import { seedProfiles } from '@/lib/profiles'
import { openMain } from '@/popover/trayApi'

// Desktop build: the sheet uses the native panels. Commands still reach the
// in-memory mock backend, which keeps exported files by path.
vi.mock('@/lib/api', async (importOriginal) => ({
  ...(await importOriginal<typeof import('@/lib/api')>()),
  isTauri: true,
}))

vi.mock('@tauri-apps/plugin-dialog', () => ({ open: vi.fn(), save: vi.fn() }))

vi.mock('@/popover/trayApi', async (importOriginal) => ({
  ...(await importOriginal<typeof import('@/popover/trayApi')>()),
  openMain: vi.fn(() => Promise.resolve()),
}))

const FILE = '/Users/tester/Desktop/Studio room.json'

function renderSheet() {
  render(<ProfileManagerSheet onClose={() => {}} />)
  return screen.findByTestId('manage-row-studio-room')
}

describe('ProfileManagerSheet import and export', () => {
  beforeEach(() => {
    resetMockBackend()
    vi.mocked(open).mockReset()
    vi.mocked(save).mockReset()
  })

  it('exports a profile through the Save panel', async () => {
    const user = userEvent.setup()
    vi.mocked(save).mockResolvedValue(FILE)
    await renderSheet()

    await user.click(screen.getByRole('button', { name: 'Export Studio room' }))

    expect(save).toHaveBeenCalledWith({
      defaultPath: 'Studio room.json',
      filters: [{ name: 'Neutrafi profile', extensions: ['json'] }],
    })
    expect(await screen.findByTestId('manage-profiles-notice')).toHaveTextContent(
      `Exported Studio room to ${FILE}.`,
    )
  })

  it('writes nothing when the Save panel is cancelled', async () => {
    const user = userEvent.setup()
    vi.mocked(save).mockResolvedValue(null)
    const exported = vi.spyOn(api, 'profileExport')
    await renderSheet()

    await user.click(screen.getByRole('button', { name: 'Export Studio room' }))

    await waitFor(() => expect(save).toHaveBeenCalled())
    expect(exported).not.toHaveBeenCalled()
    expect(screen.queryByTestId('manage-profiles-notice')).not.toBeInTheDocument()
    exported.mockRestore()
  })

  it('imports its own export as a new profile and leaves the original alone', async () => {
    const user = userEvent.setup()
    vi.mocked(save).mockResolvedValue(FILE)
    vi.mocked(open).mockResolvedValue(FILE)
    await renderSheet()
    await user.click(screen.getByRole('button', { name: 'Export Studio room' }))
    await screen.findByTestId('manage-profiles-notice')

    await user.click(screen.getByRole('button', { name: 'Import…' }))

    expect(open).toHaveBeenCalledWith({
      multiple: false,
      directory: false,
      filters: [{ name: 'Neutrafi profile', extensions: ['json'] }],
    })
    const copy = await screen.findByTestId('manage-row-studio-room-2')
    expect(within(copy).getByText('Studio room (2)')).toBeInTheDocument()
    expect(screen.getByTestId('manage-profiles-notice')).toHaveTextContent(
      'Imported Studio room as “Studio room (2)”. Your existing profiles are unchanged.',
    )
    expect(screen.getAllByRole('listitem')).toHaveLength(3)
    const original = await api.profileGet('studio-room')
    expect(original).toEqual(seedProfiles().find((profile) => profile.id === 'studio-room'))
  })

  it('imports a profile from another computer under its own id', async () => {
    const user = userEvent.setup()
    const studio = seedProfiles()[0]
    mockWriteProfileFile(
      '/tmp/friend.json',
      JSON.stringify({ ...studio, id: 'friend-room', name: 'Friend room' }),
    )
    vi.mocked(open).mockResolvedValue('/tmp/friend.json')
    await renderSheet()

    await user.click(screen.getByRole('button', { name: 'Import…' }))

    expect(await screen.findByTestId('manage-row-friend-room')).toBeInTheDocument()
    expect(screen.getByTestId('manage-profiles-notice')).toHaveTextContent('Imported Friend room.')
  })

  it.each([
    [{ schemaVersion: 2 }, 'saved by a newer version of Neutrafi'],
    [{ kind: 'something.else' }, 'This file is not a valid Neutrafi profile'],
    [{ name: '' }, 'This file is not a valid Neutrafi profile'],
  ])('rejects %o with a clear message and adds nothing', async (patch, message) => {
    const user = userEvent.setup()
    mockWriteProfileFile('/tmp/bad.json', JSON.stringify({ ...seedProfiles()[0], ...patch }))
    vi.mocked(open).mockResolvedValue('/tmp/bad.json')
    const created = vi.spyOn(api, 'profileCreate')
    await renderSheet()

    await user.click(screen.getByRole('button', { name: 'Import…' }))

    expect(await screen.findByRole('alert')).toHaveTextContent(message)
    expect(created).not.toHaveBeenCalled()
    expect(screen.getAllByRole('listitem')).toHaveLength(2)
    created.mockRestore()
  })

  it('never replaces a profile that was saved while the sheet was open', async () => {
    const user = userEvent.setup()
    await renderSheet()
    // The phone or another window saves one under the id the copy would get.
    const desk = { ...seedProfiles()[0], id: 'studio-room-copy', name: 'Desk' }
    await api.profileCreate(desk)

    await user.click(screen.getByRole('button', { name: 'Duplicate Studio room' }))

    expect(await screen.findByTestId('manage-profiles-notice')).toHaveTextContent(
      'Created Studio room copy.',
    )
    expect(await api.profileGet('studio-room-copy')).toEqual(desk)
    expect((await api.profileGet('studio-room-copy-2')).name).toBe('Studio room copy')
  })

  it('does nothing when the Open panel is cancelled', async () => {
    const user = userEvent.setup()
    vi.mocked(open).mockResolvedValue(null)
    const imported = vi.spyOn(api, 'profileImport')
    await renderSheet()

    await user.click(screen.getByRole('button', { name: 'Import…' }))

    await waitFor(() => expect(open).toHaveBeenCalled())
    expect(imported).not.toHaveBeenCalled()
    expect(screen.queryByRole('alert')).not.toBeInTheDocument()
    imported.mockRestore()
  })
})

describe('profile manager with the keyboard', () => {
  beforeEach(() => resetMockBackend())

  it('keeps the focus on the row when its buttons change', async () => {
    const user = userEvent.setup()
    await renderSheet()
    const rename = () => screen.getByRole('button', { name: 'Rename Studio room' })

    rename().focus()
    await user.keyboard('{Enter}')
    expect(screen.getByLabelText('Name for Studio room')).toHaveFocus()
    await user.keyboard('{Escape}')
    expect(rename()).toHaveFocus()

    screen.getByRole('button', { name: 'Delete Studio room' }).focus()
    await user.keyboard('{Enter}')
    expect(screen.getByRole('button', { name: 'Cancel' })).toHaveFocus()
    screen.getByRole('button', { name: 'Delete profile' }).focus()
    await user.keyboard('{Enter}')
    await waitFor(() => expect(screen.queryByTestId('manage-row-studio-room')).toBeNull())
    expect(screen.getByRole('dialog', { name: 'Manage profiles' })).toHaveFocus()
  })
})

describe('profile manager in the popover', () => {
  beforeEach(() => resetMockBackend())
  afterEach(() => window.history.pushState({}, '', '/'))

  it('hands an import to the main window instead of opening the file panel', async () => {
    window.history.pushState({}, '', '/popover')
    const user = userEvent.setup()
    const onClose = vi.fn()
    vi.mocked(openMain).mockClear()
    render(<ProfileManagerSheet onClose={onClose} />)
    await screen.findByTestId('manage-row-studio-room')

    await user.click(screen.getByRole('button', { name: 'Import…' }))

    expect(openMain).toHaveBeenCalledWith('home', undefined, '/?profiles=import')
    expect(open).not.toHaveBeenCalled()
    await waitFor(() => expect(onClose).toHaveBeenCalled())
  })

  it('names the outputs that lose their correction', async () => {
    window.history.pushState({}, '', '/popover')
    resetMockBackend()
    const user = userEvent.setup()
    await renderSheet()

    await user.click(screen.getByRole('button', { name: 'Delete Studio room' }))

    expect(await screen.findByRole('group', { name: 'Confirm delete' })).toHaveTextContent(
      'Main Output will play without a correction.',
    )
  })

  it('still warns when the outputs cannot be read', async () => {
    window.history.pushState({}, '', '/popover')
    const user = userEvent.setup()
    const read = vi.spyOn(outputsApi, 'getOutputsState').mockRejectedValue(new Error('no answer'))
    await renderSheet()

    await user.click(screen.getByRole('button', { name: 'Delete Studio room' }))

    expect(await screen.findByRole('group', { name: 'Confirm delete' })).toHaveTextContent(
      'Every output that uses it will play without a correction.',
    )
    read.mockRestore()
  })

  it('hands an export of the chosen profile to the main window', async () => {
    window.history.pushState({}, '', '/popover')
    const user = userEvent.setup()
    vi.mocked(openMain).mockClear()
    await renderSheet()

    await user.click(screen.getByRole('button', { name: 'Export Studio room' }))

    expect(openMain).toHaveBeenCalledWith('home', undefined, '/?profiles=export&id=studio-room')
    expect(save).not.toHaveBeenCalled()
  })
})

describe('profile manager opened from a handoff in the main window', () => {
  beforeEach(() => {
    resetMockBackend()
    vi.mocked(open).mockReset()
    vi.mocked(save).mockReset()
  })

  it('runs the handed-off export with the Save panel for that profile', async () => {
    vi.mocked(save).mockResolvedValue(FILE)
    const request = profileRequestFromPath('/?profiles=export&id=studio-room')
    render(<ProfileManagerSheet request={request} onClose={() => {}} />)

    expect(await screen.findByTestId('manage-profiles-notice')).toHaveTextContent(
      `Exported Studio room to ${FILE}.`,
    )
    expect(save).toHaveBeenCalledWith({
      defaultPath: 'Studio room.json',
      filters: [{ name: 'Neutrafi profile', extensions: ['json'] }],
    })
  })

  it('runs a handed-off import with the Open panel', async () => {
    vi.mocked(open).mockResolvedValue(null)
    render(<ProfileManagerSheet request={{ action: 'import' }} onClose={() => {}} />)

    await waitFor(() => expect(open).toHaveBeenCalledTimes(1))
    expect(await screen.findByTestId('manage-row-studio-room')).toBeInTheDocument()
  })
})

describe('import helpers', () => {
  const studio = seedProfiles()[0]

  it('keeps a free valid id and renames a taken or invalid one', () => {
    expect(importedProfile({ ...studio, id: 'new-room' }, ['studio-room']).id).toBe('new-room')
    expect(importedProfile(studio, ['studio-room', 'flat']).id).toBe('studio-room-2')
    // macOS file names ignore case, so ids do too.
    expect(importedProfile({ ...studio, id: 'Studio-Room' }, ['studio-room']).id).toBe(
      'studio-room-2',
    )
    expect(importedProfile({ ...studio, id: '../escape' }, []).id).toBe('escape')
    expect(importedProfile(studio, ['flat'])).toEqual(studio)
  })

  it('names an import apart from a profile that already has its name', () => {
    expect(importedProfile(studio, ['studio-room'], ['Studio room', 'Flat']).name).toBe(
      'Studio room (2)',
    )
    expect(importedProfile(studio, ['studio-room'], ['studio room', 'Studio room (2)']).name).toBe(
      'Studio room (3)',
    )
    expect(importedProfile(studio, ['flat'], ['Flat']).name).toBe('Studio room')
  })

  it('names the exported file after the profile', () => {
    expect(profileFileName('Studio room')).toBe('Studio room.json')
    expect(profileFileName('A/B: test')).toBe('A-B- test.json')
    expect(profileFileName('  ')).toBe('profile.json')
  })
})
