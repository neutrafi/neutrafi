import { render, screen, waitFor } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import * as api from '@/lib/api'
import { resetMockBackend, simulateRemotePhoneJoin } from '@/lib/mock'
import { PairingQuestion } from './PairingQuestion'
import { PairingSheet } from './PairingSheet'

describe('PairingSheet', () => {
  beforeEach(() => {
    resetMockBackend()
  })
  afterEach(() => {
    vi.restoreAllMocks()
    window.history.replaceState({}, '', '/')
  })

  it('on Windows says the firewall may ask to allow Neutrafi, and that Remote needs it', async () => {
    window.history.replaceState({}, '', '/?platform=win')
    render(<PairingSheet variant="pair" onClose={() => {}} />)
    expect(await screen.findByText(/the firewall may ask to allow Neutrafi/)).toBeInTheDocument()
    expect(screen.getByText(/Remote needs that access/)).toBeInTheDocument()
  })

  it('follows a phone connecting without polling', async () => {
    render(<PairingSheet variant="survey" onClose={() => {}} />)
    expect(await screen.findByText('Waiting for your phone…')).toBeInTheDocument()
    simulateRemotePhoneJoin()
    expect(await screen.findByText('Pixel 8 connected')).toBeInTheDocument()
  })

  it('keeps the focus inside when the pressed button goes away', async () => {
    const user = userEvent.setup()
    render(
      <>
        <PairingSheet variant="survey" onClose={() => {}} />
        <PairingQuestion />
      </>,
    )
    await user.click(await screen.findByRole('button', { name: 'Simulate pairing' }))
    await user.click(await screen.findByRole('button', { name: 'Allow' }))
    expect(await screen.findByText('Pixel 8 connected')).toBeInTheDocument()
    const dialog = screen.getByRole('dialog', { name: 'Use your phone as the mic' })
    expect(dialog.contains(document.activeElement)).toBe(true)
  })

  it('stops showing a code that no longer works', async () => {
    let changed = () => {}
    vi.spyOn(api, 'subscribeRemoteStatus').mockImplementation((onChange) => {
      changed = onChange
      return Promise.resolve(() => {})
    })
    render(<PairingSheet variant="pair" onClose={() => {}} />)
    const countdown = await screen.findByTestId('phone-handoff-countdown')
    await waitFor(() => expect(countdown).toHaveTextContent(/Expires in/))
    // Five wrong tries on a phone end the code before its time is up.
    const status = await api.remoteSurveyStatus()
    vi.spyOn(api, 'remoteSurveyStatus').mockResolvedValue({ ...status, pairing: undefined })
    changed()
    await waitFor(() =>
      expect(countdown).toHaveTextContent('No active code. Choose New code to get one.'),
    )
    expect(screen.getByTestId('phone-handoff-code')).toHaveTextContent('— — —')
  })

  it('puts the used code away once the phone is connected', async () => {
    let changed = () => {}
    vi.spyOn(api, 'subscribeRemoteStatus').mockImplementation((onChange) => {
      changed = onChange
      return Promise.resolve(() => {})
    })
    const user = userEvent.setup()
    render(<PairingSheet variant="pair" onClose={() => {}} />)
    const countdown = await screen.findByTestId('phone-handoff-countdown')
    await waitFor(() => expect(countdown).toHaveTextContent(/Expires in/))
    const status = { ...(await api.remoteSurveyStatus()), phoneConnected: false }
    const remote = { ...status.remote, connectedPhones: 1 }
    const spy = vi.spyOn(api, 'remoteSurveyStatus')
    // Another phone was connected already: this code still waits for the new one.
    spy.mockResolvedValue({ ...status, remote })
    changed()
    expect(await screen.findByText('Waiting for your phone…')).toBeVisible()
    spy.mockResolvedValue({ ...status, remote, pairing: undefined })
    changed()
    expect(await screen.findByText('Phone connected')).toBeVisible()
    expect(countdown.closest('.hidden')).not.toBeNull()
    await user.click(screen.getByRole('button', { name: 'Pair another phone' }))
    await waitFor(() => expect(countdown.closest('.hidden')).toBeNull())
    expect(countdown).toHaveTextContent(/Expires in/)
  })

  it('on macOS shows no firewall line and the close button says pairing', async () => {
    window.history.replaceState({}, '', '/?platform=mac')
    render(<PairingSheet variant="pair" onClose={() => {}} />)
    expect(await screen.findByRole('button', { name: 'Close pairing' })).toBeInTheDocument()
    expect(screen.queryByText(/the firewall may ask/)).not.toBeInTheDocument()
  })
})
