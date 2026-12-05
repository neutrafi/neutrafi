import { fireEvent, render, screen, waitFor, within } from '@testing-library/react'
import { beforeEach, describe, expect, it } from 'vitest'
import * as api from '@/lib/api'
import { resetMockBackend } from '@/lib/mock'
import { resetOutputsMock } from '@/lib/outputsApi'
import { PopoverPage, litStages, outputLine, popoverStatus } from './PopoverPage'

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
    expect(popoverStatus(false, true, false, true)).toEqual({ label: 'Bypassed', tone: 'bypassed' })
    // Bypass only matters while audio runs through the chain.
    expect(popoverStatus(false, false, false, true)).toEqual({
      label: 'Processing off',
      tone: 'danger',
    })
  })

  it('lights Out while audio flows and Corr only while correction is heard', () => {
    expect([...litStages(true, true)].sort()).toEqual(['Corr', 'Out'])
    expect([...litStages(true, false)]).toEqual(['Out'])
    expect(litStages(false, true).size).toBe(0)
  })

  it('names the volume path on the output line', () => {
    expect(outputLine('Audient iD14', 'usb')).toBe('Audient iD14 · USB volume')
    expect(outputLine('Studio Display', 'hardware')).toBe('Studio Display · hardware volume')
    expect(outputLine('Main Output', 'software')).toBe('Main Output · software volume')
  })

  it('keeps Open Neutrafi and Close reachable and shows the correction state', async () => {
    render(<PopoverPage />)
    expect(screen.getByRole('button', { name: 'Close popover' })).toBeInTheDocument()
    expect(screen.getByRole('button', { name: 'Popover settings' })).toBeInTheDocument()
    const status = await screen.findByTestId('correction-status')
    await waitFor(() => expect(status).toHaveTextContent(/Correction on/))
    await waitFor(() => expect(status).toHaveTextContent(/On · Studio room/))
    expect(screen.getByRole('list', { name: 'Signal path' })).toHaveTextContent(/Corr off/)
  })
})
