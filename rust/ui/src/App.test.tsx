import { act, fireEvent, render, screen, waitFor } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { beforeEach, describe, expect, it, vi } from 'vitest'
import App from './App'
import * as api from './lib/api'
import { getConfig } from './lib/configApi'
import { resetMockBackend } from './lib/mock'
import { seedProfiles } from './lib/profiles'
import { addMonths } from './lib/reminder'
import { STORAGE_KEY } from './lib/theme'
import type { Profile } from './types'

function roomProfile(id: string, name: string, monthsAgo: number): Profile {
  const base = structuredClone(seedProfiles()[0])
  if (base.correction.mode !== 'room') throw new Error('expected a room seed profile')
  base.id = id
  base.name = name
  base.provenance = [
    {
      source: base.correction.path,
      licence: 'user-supplied measurement; source terms apply',
      retrievedAt: addMonths(new Date(), -monthsAgo).toISOString(),
      sha256: 'a'.repeat(64),
    },
  ]
  return base
}

describe('App', () => {
  beforeEach(() => {
    resetMockBackend()
  })

  it('renders the app shell with the Home surface', async () => {
    render(<App />)
    expect(await screen.findByRole('heading', { name: 'Home' })).toBeInTheDocument()
    expect(screen.getByRole('tablist', { name: 'Sections' })).toBeInTheDocument()
    expect(screen.getByRole('tab', { name: 'Home' })).toHaveAttribute('aria-selected', 'true')
    expect(screen.getByRole('slider', { name: 'Master volume' })).toHaveAttribute(
      'aria-valuenow',
      '68',
    )
    expect(screen.getByTestId('status-badge')).toHaveTextContent('Not running')
    expect(screen.getByRole('tab', { name: 'Settings' })).toBeInTheDocument()
  })

  it('opens with the switch on, claims nothing and starts no audio by itself', async () => {
    const start = vi.spyOn(api, 'startAudio')
    render(<App />)
    await waitFor(() => expect(screen.getByTestId('correction-switch')).toBeChecked())
    expect(screen.getByTestId('correction-status')).toHaveTextContent('Not running')
    expect(start).not.toHaveBeenCalled()
    start.mockRestore()
  })

  it('keeps the switch as the user left it when the profile changes', async () => {
    const user = userEvent.setup()
    render(<App />)
    const toggle = await screen.findByTestId('correction-switch')
    await waitFor(() => expect(toggle).toBeChecked())
    const choose = async (from: RegExp, to: RegExp) => {
      await user.click(screen.getAllByRole('button', { name: from })[0])
      await user.click(await screen.findByRole('menuitemradio', { name: to }))
    }
    await choose(/Studio room/, /Flat/)
    await waitFor(async () => expect((await api.getCorrection()).stageCount).toBe(0))
    expect(toggle).toBeChecked()

    await user.click(toggle)
    await choose(/Flat/, /Studio room/)
    await waitFor(async () => expect((await api.getCorrection()).stageCount).toBeGreaterThan(0))
    expect(toggle).not.toBeChecked()
    expect((await api.getCorrection()).settings.enabled).toBe(false)
  })

  it('switches to the EQ tab and adds a band from the inspector empty state', async () => {
    render(<App />)
    fireEvent.click(await screen.findByRole('tab', { name: 'EQ' }))
    expect(await screen.findByRole('heading', { name: 'EQ' })).toBeInTheDocument()
    fireEvent.click(screen.getByRole('button', { name: 'Graphic' }))
    expect(screen.getByText('Graphic EQ')).toBeInTheDocument()
    fireEvent.click(screen.getByRole('button', { name: 'Parametric' }))
    const addBand = await screen.findByRole('button', { name: /add band/i })
    fireEvent.click(addBand)
    expect(await screen.findByRole('heading', { name: 'Band 1' })).toBeInTheDocument()
    expect(screen.getByLabelText('Type')).toBeInTheDocument()
  })

  async function editFlatTarget(user: ReturnType<typeof userEvent.setup>) {
    await user.click(await screen.findByTestId('profile-chip'))
    await user.click(await screen.findByRole('menuitemradio', { name: /Flat/ }))
    await waitFor(() => expect(screen.getByTestId('profile-chip')).toHaveTextContent('Flat'))

    await user.click(screen.getByRole('tab', { name: 'EQ' }))
    await user.click(await screen.findByRole('button', { name: 'Target' }))
    // The Flat preset is the pressed-state button; the profile chip also starts with "Flat".
    const preset = (await screen.findAllByRole('button', { name: /^Flat/ })).find((el) =>
      el.hasAttribute('aria-pressed'),
    )
    if (!preset) throw new Error('Flat preset not found')
    await user.click(preset)
  }

  it('asks before a profile switch drops unsaved Target edits', async () => {
    const user = userEvent.setup()
    render(<App />)
    await editFlatTarget(user)

    await user.click(screen.getByTestId('profile-chip'))
    await user.click(await screen.findByRole('menuitemradio', { name: /Studio room/ }))

    const dialog = await screen.findByRole('dialog', { name: 'Save target changes?' })
    expect(dialog).toHaveTextContent('Your unsaved Target edits belong to Flat.')
    await user.click(screen.getByRole('button', { name: 'Cancel' }))
    expect(screen.queryByRole('dialog')).not.toBeInTheDocument()
    expect(screen.getByTestId('profile-chip')).toHaveTextContent('Flat')
  })

  it('discards Target edits and switches when asked to', async () => {
    const user = userEvent.setup()
    render(<App />)
    await editFlatTarget(user)

    await user.click(screen.getByTestId('profile-chip'))
    await user.click(await screen.findByRole('menuitemradio', { name: /Studio room/ }))
    await user.click(await screen.findByRole('button', { name: 'Discard and switch' }))

    await waitFor(() => expect(screen.getByTestId('profile-chip')).toHaveTextContent('Studio room'))
    expect(screen.queryByRole('dialog')).not.toBeInTheDocument()
  })

  it('saves Target edits into the current profile, then switches', async () => {
    const user = userEvent.setup()
    render(<App />)
    await editFlatTarget(user)

    await user.click(screen.getByTestId('profile-chip'))
    await user.click(await screen.findByRole('menuitemradio', { name: /Studio room/ }))
    const save = vi.spyOn(api, 'profileSave')
    await user.click(await screen.findByRole('button', { name: 'Save and switch' }))

    await waitFor(() => expect(screen.getByTestId('profile-chip')).toHaveTextContent('Studio room'))
    expect(screen.queryByRole('dialog')).not.toBeInTheDocument()
    // The edits go into the profile being left, not into a new one.
    const flat = (await api.profileList()).profiles.find((row) => row.name === 'Flat')
    expect(save).toHaveBeenCalledTimes(1)
    expect(save.mock.calls[0][0].id).toBe(flat?.id)
    save.mockRestore()
    expect(screen.queryByText('Kept your unsaved target as My target.')).not.toBeInTheDocument()
    const saved = await api.profileList()
    expect(saved.profiles.map((row) => row.name)).not.toContain('My target')
  })

  it('shows a failed save in the dialog and stays on the current profile', async () => {
    const user = userEvent.setup()
    const save = vi.spyOn(api, 'profileSave').mockRejectedValueOnce(new Error('disk full'))
    render(<App />)
    await editFlatTarget(user)

    await user.click(screen.getByTestId('profile-chip'))
    await user.click(await screen.findByRole('menuitemradio', { name: /Studio room/ }))
    await user.click(await screen.findByRole('button', { name: 'Save and switch' }))

    expect(await screen.findByRole('alert')).toHaveTextContent('disk full')
    expect(screen.getByRole('dialog', { name: 'Save target changes?' })).toBeInTheDocument()
    expect(screen.getByTestId('profile-chip')).toHaveTextContent('Flat')
    save.mockRestore()
  })

  it('keeps unsaved Target edits when the profile list refreshes', async () => {
    const user = userEvent.setup()
    render(<App />)
    await editFlatTarget(user)
    expect(screen.getByTestId('target-state-chip')).toHaveTextContent('Auditioning')

    const refresh = vi.spyOn(api, 'correctionApplyProfile')
    refresh.mockClear()
    act(() => {
      window.dispatchEvent(new Event('neutrafi:profiles-changed'))
    })
    await waitFor(() => expect(refresh).toHaveBeenCalled())
    expect(screen.getByTestId('target-state-chip')).toHaveTextContent('Auditioning')
    refresh.mockRestore()
  })

  it('saves Target edits onto a profile renamed while they were unsaved', async () => {
    const user = userEvent.setup()
    render(<App />)
    await editFlatTarget(user)
    const list = await api.profileList()
    const flat = await api.profileGet(list.activeId ?? '')
    await api.profileSave({ ...flat, name: 'Desk flat' })
    act(() => {
      window.dispatchEvent(new Event('neutrafi:profiles-changed'))
    })
    await waitFor(() => expect(screen.getByTestId('profile-chip')).toHaveTextContent('Desk flat'))

    await user.click(screen.getByRole('button', { name: 'Save to profile' }))
    await waitFor(async () => {
      const saved = await api.profileGet(flat.id)
      expect(saved.name).toBe('Desk flat')
      expect(saved.eq.target.preset).toBe('flat')
    })
    expect(screen.getByTestId('target-state-chip')).toHaveTextContent('Saved')
  })

  it('only shows Correction on while the system-audio path runs', async () => {
    render(<App />)
    await waitFor(() => expect(screen.getByTestId('status-badge')).toHaveTextContent('Not running'))
    fireEvent.click(screen.getByTestId('audio-start'))
    await waitFor(() =>
      expect(screen.getByTestId('status-badge')).toHaveTextContent('Correction on'),
    )
    expect(screen.getByTestId('status-badge')).toHaveAttribute('data-tone', 'live')
  })

  it('bypassing from the Home surface never turns Correction off', async () => {
    render(<App />)
    await waitFor(() => expect(screen.getByTestId('status-badge')).toHaveTextContent('Not running'))
    fireEvent.click(screen.getByTestId('audio-start'))
    await waitFor(() =>
      expect(screen.getByTestId('correction-status')).toHaveTextContent(/^Correction on · /),
    )
    const switchControl = await screen.findByRole('switch', { name: 'Correction' })
    expect(switchControl).toBeChecked()
    const bypass = screen.getByTestId('bypass-button')
    fireEvent.pointerDown(bypass)
    expect(screen.getByTestId('status-badge')).toHaveTextContent('Bypassed')
    expect(screen.getByTestId('correction-status')).toHaveTextContent('Bypassed')
    fireEvent.pointerUp(bypass)
    expect(switchControl).toBeChecked()
    expect(screen.getByTestId('correction-status')).toHaveTextContent(/^Correction on · /)
  })

  it('runs Correction on Linux: the switch is live and states no unavailable reason', async () => {
    window.history.replaceState({}, '', '/?platform=linux')
    render(<App />)
    const toggle = await screen.findByRole('switch', { name: 'Correction' })
    await waitFor(() => expect(toggle).toBeEnabled())
    expect(
      screen.queryByText('Live correction needs macOS 14.2 or newer, or PipeWire on Linux.'),
    ).not.toBeInTheDocument()
    // Turning it off works on Linux as on macOS.
    fireEvent.click(toggle)
    await waitFor(async () => expect((await api.getCorrection()).settings.enabled).toBe(false))
    window.history.replaceState({}, '', '/')
  })

  it('updates the re-measure reminder when the profile switches on Home', async () => {
    const user = userEvent.setup()
    window.localStorage.removeItem('neutrafi.reminderSnoozedUntil')
    const oldRoom = roomProfile('old-room', 'Old room', 4)
    const newRoom = roomProfile('new-room', 'New room', 1)
    await api.profileSave(oldRoom)
    await api.profileSave(newRoom)
    await api.profileActivate(oldRoom.id)
    render(<App />)

    expect(await screen.findByTestId('re-measure-notice')).toHaveTextContent('Old room')

    await user.click(screen.getByTestId('profile-chip'))
    await user.click(await screen.findByRole('menuitemradio', { name: /New room/ }))
    await waitFor(() => expect(screen.getByTestId('profile-chip')).toHaveTextContent('New room'))

    expect(screen.queryByTestId('re-measure-notice')).not.toBeInTheDocument()
  })

  it('persists appearance in the config file and keeps a first-paint cache', async () => {
    const { unmount } = render(<App />)
    fireEvent.click(await screen.findByRole('tab', { name: 'Settings' }))
    fireEvent.click(await screen.findByRole('button', { name: 'Dark' }))
    expect(document.documentElement.dataset.theme).toBe('dark')
    expect(document.documentElement.dataset.mode).toBe('dark')
    await waitFor(async () => {
      expect((await getConfig()).config.appearance.theme).toBe('dark')
    })
    expect(window.localStorage.getItem(STORAGE_KEY)).toContain('"theme":"dark"')
    unmount()
    // Clear only the first-paint cache; the config file is still the truth.
    window.localStorage.removeItem(STORAGE_KEY)
    render(<App />)
    expect(await screen.findByRole('tab', { name: 'Settings' })).toBeInTheDocument()
    await waitFor(() => expect(document.documentElement.dataset.theme).toBe('dark'))
  })
})
