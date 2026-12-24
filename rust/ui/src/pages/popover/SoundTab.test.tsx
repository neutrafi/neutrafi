import { fireEvent, render, screen, waitFor, within } from '@testing-library/react'
import { beforeEach, describe, expect, it, vi } from 'vitest'
import * as api from '@/lib/api'
import { mockInvoke, mockSetCorrectionFault, resetMockBackend, resetOutputsMock } from '@/lib/mock'
import { CorrectionProvider } from '@/hooks/useCorrection'
import type { MasterVolume } from '@/hooks/useMasterVolume'
import { PopoverPage } from '../PopoverPage'
import { outputLine, SoundTab } from './SoundTab'

describe('Sound tab', () => {
  beforeEach(() => {
    resetMockBackend()
    resetOutputsMock()
  })

  it('renders the Sound tab: knob, main switch, profile and output', async () => {
    render(<PopoverPage />)
    const popover = screen.getByTestId('dense-popover')
    expect(within(popover).getByRole('slider', { name: 'Master volume' })).toBeInTheDocument()
    expect(await screen.findByRole('switch', { name: 'Neutrafi' })).toBeInTheDocument()
    expect(screen.getByTestId('bypass-button')).toHaveTextContent('Hold to bypass')
    expect(await screen.findByTestId('popover-output')).toHaveTextContent('Main Output')
    expect(screen.getByTestId('profile-chip')).toHaveTextContent('Studio room')
  })

  it('switching profile from the chip activates it in the backend', async () => {
    render(<PopoverPage />)
    const chip = await screen.findByTestId('profile-chip')
    await waitFor(() => expect(chip).toHaveTextContent('Studio room'))
    fireEvent.click(chip)
    const list = await api.profileList()
    const other = list.profiles.find((profile) => profile.id !== list.activeId)
    expect(other).toBeDefined()
    fireEvent.click(await screen.findByRole('menuitemradio', { name: new RegExp(other!.name) }))
    await waitFor(async () => expect((await api.profileList()).activeId).toBe(other!.id))
    await waitFor(() => expect(chip).toHaveTextContent(other!.name))
  })

  it('shows Muted and Unmute on a muted output in the popover', async () => {
    await mockInvoke('volume_toggle_mute')
    render(<PopoverPage />)
    const unmute = await screen.findByRole('button', { name: 'Unmute' })
    expect(screen.getByText('Muted')).toBeInTheDocument()
    fireEvent.click(unmute)
    await waitFor(() =>
      expect(screen.queryByRole('button', { name: 'Unmute' })).not.toBeInTheDocument(),
    )
  })

  const MASTER: MasterVolume = {
    value: 100,
    loaded: true,
    writable: true,
    mode: 'software',
    path: 'software',
    deviceId: 'out-main',
    output: null,
    outputError: null,
    reason: null,
    muted: false,
    writeError: null,
    setValue: () => {},
    toggleMute: () => {},
  }
  const tab = (master: Partial<MasterVolume>) => (
    <CorrectionProvider enabled={false} onEnabledChange={() => {}}>
      <SoundTab master={{ ...MASTER, ...master }} outputMissing={false} headroomDb={null} />
    </CorrectionProvider>
  )

  it('says why the knob is off on a muted output too', () => {
    const reason = 'This output has no volume of its own.'
    render(tab({ writable: false, reason, muted: true }))
    expect(screen.getByRole('button', { name: 'Unmute' })).toBeInTheDocument()
    expect(screen.getByText(reason)).toBeInTheDocument()
  })

  it('ends a drag of the knob when another output takes over', () => {
    const setValue = vi.fn()
    HTMLElement.prototype.setPointerCapture = vi.fn()
    const knob = () => screen.getByRole('slider', { name: 'Master volume' })
    const { rerender } = render(tab({ value: 70, setValue }))
    fireEvent.pointerDown(knob(), { pointerId: 1, clientY: 100 })
    fireEvent.pointerMove(knob(), { pointerId: 1, clientY: 90 })
    expect(setValue).toHaveBeenLastCalledWith(75)

    rerender(tab({ value: 20, setValue, deviceId: 'out-builtin' }))
    fireEvent.pointerMove(knob(), { pointerId: 1, clientY: 88 })
    expect(setValue).toHaveBeenCalledTimes(1)
  })

  it('bypasses with the main button of a mouse only', async () => {
    render(<PopoverPage />)
    const bypass = await screen.findByTestId('bypass-button')
    await waitFor(() => expect(bypass).toBeEnabled())
    fireEvent.pointerDown(bypass, { button: 2 })
    expect(bypass).toHaveAttribute('aria-pressed', 'false')
    fireEvent.pointerDown(bypass, { button: 0 })
    expect(bypass).toHaveAttribute('aria-pressed', 'true')
  })

  it('names the volume path on the output line', () => {
    expect(outputLine('Audient iD14', 'usb')).toBe('Audient iD14 · USB volume')
    expect(outputLine('Studio Display', 'hardware')).toBe('Studio Display · hardware volume')
    expect(outputLine('Main Output', 'software')).toBe('Main Output · software volume')
  })

  it('says Stopped, not On, after a correction fault, with the reason and a restart', async () => {
    mockSetCorrectionFault(true)
    render(<PopoverPage />)
    fireEvent.click(await screen.findByTestId('audio-start'))
    const status = screen.getByTestId('switch-status')
    await waitFor(() => expect(status).toHaveTextContent(/Stopped/))
    expect(status).not.toHaveTextContent(/On ·/)
    expect(screen.getByRole('alert')).toHaveTextContent('Neutrafi stopped after an internal error')
    expect(screen.getByTestId('correction-restart')).toHaveTextContent('Restart Neutrafi')
  })

  it('says why a Windows output format cannot be corrected, with nothing to start', async () => {
    window.history.replaceState({}, '', '/?platform=win&mockEffect=unsupported_format')
    render(<PopoverPage />)
    expect(await screen.findByTestId('effect-message')).toHaveTextContent(
      'Neutrafi needs 2 to 8 channels',
    )
    expect(screen.queryByTestId('audio-start')).not.toBeInTheDocument()
    window.history.replaceState({}, '', '/')
  })

  it('says only once that a Windows output is not set up, after a start failed on it', async () => {
    window.history.replaceState({}, '', '/?platform=win&mockEffect=not_set_up')
    render(<PopoverPage />)
    await screen.findByTestId('effect-setup-notice')
    expect(screen.getAllByText(/Neutrafi is not set up on Speakers\./)).toHaveLength(1)
    expect(screen.queryByText(/Audio failed/)).not.toBeInTheDocument()
    window.history.replaceState({}, '', '/')
  })

  it('says why Bypass is unavailable while Neutrafi is off', async () => {
    render(<PopoverPage />)
    const toggle = await screen.findByRole('switch', { name: 'Neutrafi' })
    if (toggle.getAttribute('aria-checked') === 'true') fireEvent.click(toggle)
    await waitFor(() => expect(screen.getByTestId('bypass-button')).toBeDisabled())
    expect(screen.getByText('Turn Neutrafi on to bypass.')).toBeInTheDocument()
  })

  it('Verify opens the room of the output that plays, not the room measured last', async () => {
    const room = { version: 1, name: 'Room', points: 5, activePoints: 5, verifiedAt: Date.now() }
    const rooms = [
      { ...room, profileId: 'room-tv', output: 'tv' },
      { ...room, profileId: 'studio-room', output: 'other' },
    ]
    window.localStorage.setItem('neutrafi.survey.rooms.v1', JSON.stringify(rooms))
    window.history.replaceState(null, '', '/popover')
    render(<PopoverPage />)
    fireEvent.click(await screen.findByRole('button', { name: 'Verify' }))
    await waitFor(() => expect(window.location.pathname).toBe('/calibrate/verify'))
    expect(window.location.search).toBe('?profile=studio-room')
  })

  it('Measure opens the measurement directly when no room profile is saved', async () => {
    window.localStorage.clear()
    window.history.replaceState(null, '', '/popover')
    render(<PopoverPage />)
    fireEvent.click(await screen.findByRole('button', { name: 'Measure' }))
    await waitFor(() => expect(window.location.pathname).toBe('/calibrate/survey'))
    expect(window.location.search).toBe('?mode=new')
  })
})
