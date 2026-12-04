import { fireEvent, render, screen, waitFor, within } from '@testing-library/react'
import { beforeEach, describe, expect, it } from 'vitest'
import * as api from '@/lib/api'
import { resetMockBackend } from '@/lib/mock'
import { resetOutputsMock } from '@/lib/outputsApi'
import { PopoverPage, popoverStatus } from './PopoverPage'

describe('PopoverPage', () => {
  beforeEach(() => {
    resetMockBackend()
    resetOutputsMock()
  })

  it('renders the dense console: knob, correction, profile, output and Open Neutrafi', async () => {
    render(<PopoverPage />)
    const popover = screen.getByTestId('dense-popover')
    expect(within(popover).getByRole('slider', { name: 'Master volume' })).toBeInTheDocument()
    expect(await screen.findByRole('switch', { name: 'Correction' })).toBeInTheDocument()
    expect(screen.getByTestId('bypass-button')).toHaveTextContent('Hold to bypass')
    expect(screen.getByRole('button', { name: 'Open Neutrafi' })).toBeInTheDocument()
    expect(await screen.findByTestId('popover-output')).toHaveTextContent('Main Output')
    expect(screen.getByTestId('profile-chip')).toHaveTextContent('Studio room')
    // Processing is idle in the mock backend.
    expect(screen.getByTestId('status-badge')).toHaveTextContent('Processing off')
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

  it('maps processing and output state to the header status word', () => {
    expect(popoverStatus(true, true, false)).toEqual({ label: 'Output missing', tone: 'danger' })
    expect(popoverStatus(false, false, true).label).toBe('Starting…')
    expect(popoverStatus(false, true, false)).toEqual({ label: 'Live', tone: 'live' })
    expect(popoverStatus(false, false, false)).toEqual({ label: 'Processing off', tone: 'danger' })
  })
})
