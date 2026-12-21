import { fireEvent, render, screen, waitFor, within } from '@testing-library/react'
import { beforeEach, describe, expect, it } from 'vitest'
import * as api from '@/lib/api'
import { mockInvoke, mockSetCorrectionFault, resetMockBackend } from '@/lib/mock'
import { resetOutputsMock } from '@/lib/outputsApi'
import { PopoverPage } from '../PopoverPage'
import { outputLine } from './SoundTab'

describe('Sound tab', () => {
  beforeEach(() => {
    resetMockBackend()
    resetOutputsMock()
  })

  it('renders the Sound tab: knob, correction, profile and output', async () => {
    render(<PopoverPage />)
    const popover = screen.getByTestId('dense-popover')
    expect(within(popover).getByRole('slider', { name: 'Master volume' })).toBeInTheDocument()
    expect(await screen.findByRole('switch', { name: 'Correction' })).toBeInTheDocument()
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

  it('names the volume path on the output line', () => {
    expect(outputLine('Audient iD14', 'usb')).toBe('Audient iD14 · USB volume')
    expect(outputLine('Studio Display', 'hardware')).toBe('Studio Display · hardware volume')
    expect(outputLine('Main Output', 'software')).toBe('Main Output · software volume')
  })

  it('says Stopped, not Correction on, after a correction fault, with the reason and a restart', async () => {
    mockSetCorrectionFault(true)
    render(<PopoverPage />)
    fireEvent.click(await screen.findByTestId('audio-start'))
    const status = screen.getByTestId('correction-status')
    await waitFor(() => expect(status).toHaveTextContent(/Stopped/))
    expect(status).not.toHaveTextContent(/Correction on/)
    expect(screen.getByRole('alert')).toHaveTextContent(
      'Correction stopped after an internal error',
    )
    expect(screen.getByTestId('correction-restart')).toHaveTextContent('Restart correction')
  })

  it('says why Bypass is unavailable while Correction is off', async () => {
    render(<PopoverPage />)
    const toggle = await screen.findByRole('switch', { name: 'Correction' })
    if (toggle.getAttribute('aria-checked') === 'true') fireEvent.click(toggle)
    await waitFor(() => expect(screen.getByTestId('bypass-button')).toBeDisabled())
    expect(screen.getByText('Turn Correction on to bypass.')).toBeInTheDocument()
  })

  it('Measure opens the measurement directly when no room profile is saved', async () => {
    window.localStorage.removeItem('neutrafi.survey.room-profile.v1')
    window.history.replaceState(null, '', '/popover')
    render(<PopoverPage />)
    fireEvent.click(await screen.findByRole('button', { name: 'Measure' }))
    await waitFor(() => expect(window.location.pathname).toBe('/calibrate/survey'))
    expect(window.location.search).toBe('?mode=new')
  })
})
