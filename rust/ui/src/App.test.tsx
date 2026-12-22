import { act, fireEvent, render, renderHook, screen, waitFor } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { beforeEach, describe, expect, it, vi } from 'vitest'
import App from './App'
import { AccessibleDialog } from './components/apps/AccessibleDialog'
import { useSystemAudio } from './hooks/useSystemAudio'
import * as api from './lib/api'
import { getConfig } from './lib/configApi'
import { resetMockBackend } from './lib/mock'
import { seedProfiles } from './lib/profiles'
import { addMonths } from './lib/reminder'
import { outputSounds } from './lib/soundsApi'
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

  it('opens a tab with Ctrl and its number, on a French keyboard too', async () => {
    render(<App />)
    const selected = (name: string) =>
      expect(screen.getByRole('tab', { name })).toHaveAttribute('aria-selected', 'true')
    await screen.findByRole('tab', { name: 'Home' })
    fireEvent.keyDown(window, { key: '5', code: 'Digit5', ctrlKey: true })
    selected('Apps')
    fireEvent.keyDown(window, { key: '(', code: 'Digit5', ctrlKey: true })
    fireEvent.keyDown(window, { key: '-', code: 'Digit6', ctrlKey: true })
    selected('Outputs')
    fireEvent.keyDown(window, { key: '!', code: 'Digit1', ctrlKey: true, shiftKey: true })
    selected('Outputs')
  })

  it('keeps the page while a dialog is open', async () => {
    render(<App />)
    await screen.findByRole('tab', { name: 'Home' })
    render(<AccessibleDialog title="Edit" onClose={() => {}} />)
    fireEvent.keyDown(window, { key: '5', code: 'Digit5', ctrlKey: true })
    expect(screen.getByRole('tab', { name: 'Home' })).toHaveAttribute('aria-selected', 'true')
  })

  it('shows the rate that audio runs at, and none while it is stopped', async () => {
    render(<App />)
    const strip = await screen.findByRole('group', { name: /Signal path/ })
    expect(strip).not.toHaveTextContent('kHz')
    const idle = await api.audioStatus()
    const running = { ...idle, running: true, sampleRate: 96_000 }
    const start = vi.spyOn(api, 'startAudio').mockResolvedValue(running)
    const status = vi.spyOn(api, 'audioStatus').mockResolvedValue(running)
    const { result } = renderHook(() => useSystemAudio())
    await act(() => result.current.start())
    await waitFor(() => expect(strip).toHaveTextContent('96 kHz'))
    status.mockResolvedValue(idle)
    await act(() => result.current.stop())
    await waitFor(() => expect(strip).not.toHaveTextContent('kHz'))
    start.mockRestore()
    status.mockRestore()
  })

  it('starts each tab and each Settings section at its top', async () => {
    const user = userEvent.setup()
    render(<App />)
    const area = await screen.findByRole('tabpanel')
    area.scrollTop = 400
    await user.click(screen.getByRole('tab', { name: 'Settings' }))
    expect(area.scrollTop).toBe(0)
    area.scrollTop = 400
    await user.click(screen.getByRole('button', { name: 'Shortcuts' }))
    expect(area.scrollTop).toBe(0)
  })

  it('opens with the switch on, claims nothing and starts no audio by itself', async () => {
    const start = vi.spyOn(api, 'startAudio')
    render(<App />)
    await waitFor(() => expect(screen.getByTestId('main-switch')).toBeChecked())
    expect(screen.getByTestId('switch-status')).toHaveTextContent('Not running')
    expect(start).not.toHaveBeenCalled()
    start.mockRestore()
  })

  it('keeps the switch as the user left it when the profile changes', async () => {
    const user = userEvent.setup()
    render(<App />)
    const toggle = await screen.findByTestId('main-switch')
    await waitFor(() => expect(toggle).toBeChecked())
    const choose = async (from: RegExp, to: RegExp) => {
      await user.click(screen.getAllByRole('button', { name: from })[0])
      await user.click(await screen.findByRole('menuitemradio', { name: to }))
    }
    await choose(/Studio room/, /^Flat/)
    await waitFor(async () => expect((await api.getCorrection()).stageCount).toBe(0))
    expect(toggle).toBeChecked()

    await user.click(toggle)
    await choose(/Flat/, /^Studio room/)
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

  it('saves a Target edit to the output as it is made', async () => {
    const user = userEvent.setup()
    render(<App />)
    await user.click(await screen.findByTestId('profile-chip'))
    await user.click(await screen.findByRole('menuitemradio', { name: /^Flat/ }))
    await waitFor(() => expect(screen.getByTestId('profile-chip')).toHaveTextContent('Flat'))
    await user.click(screen.getByRole('tab', { name: 'EQ' }))
    await user.click(await screen.findByRole('button', { name: 'Target' }))
    await user.click(await screen.findByRole('button', { name: /^Preference/ }))

    await waitFor(async () =>
      expect((await outputSounds()).sounds['out-main'].target.preset).toBe('preference'),
    )
    // It belongs to the output, so another correction leaves it alone.
    act(() => {
      window.dispatchEvent(new Event('neutrafi:profiles-changed'))
    })
    expect(screen.getByRole('button', { name: /^Preference/ })).toHaveAttribute(
      'aria-pressed',
      'true',
    )
    expect(screen.queryByRole('dialog')).not.toBeInTheDocument()
  })

  it('says On only while the system-audio path runs', async () => {
    render(<App />)
    await waitFor(() => expect(screen.getByTestId('status-badge')).toHaveTextContent('Not running'))
    fireEvent.click(screen.getByTestId('audio-start'))
    await waitFor(() =>
      expect(screen.getByTestId('status-badge')).toHaveTextContent('On · Studio room'),
    )
    expect(screen.getByTestId('status-badge')).toHaveAttribute('data-tone', 'live')
  })

  it('bypassing from the Home surface never turns Neutrafi off', async () => {
    render(<App />)
    await waitFor(() => expect(screen.getByTestId('status-badge')).toHaveTextContent('Not running'))
    fireEvent.click(screen.getByTestId('audio-start'))
    await waitFor(() =>
      expect(screen.getByTestId('switch-status')).toHaveTextContent('On · Studio room'),
    )
    const switchControl = await screen.findByRole('switch', { name: 'Neutrafi' })
    expect(switchControl).toBeChecked()
    const bypass = screen.getByTestId('bypass-button')
    fireEvent.pointerDown(bypass)
    expect(screen.getByTestId('status-badge')).toHaveTextContent('Bypassed · Original sound')
    expect(screen.getByTestId('switch-status')).toHaveTextContent('Bypassed · Original sound')
    fireEvent.pointerUp(bypass)
    expect(switchControl).toBeChecked()
    await waitFor(() =>
      expect(screen.getByTestId('switch-status')).toHaveTextContent('On · Studio room'),
    )
  })

  it('runs on Linux: the switch is live and states no unavailable reason', async () => {
    window.history.replaceState({}, '', '/?platform=linux')
    render(<App />)
    const toggle = await screen.findByRole('switch', { name: 'Neutrafi' })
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
    await user.click(await screen.findByRole('menuitemradio', { name: /^New room/ }))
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
