import { render, screen, waitFor } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { beforeEach, describe, expect, it } from 'vitest'
import { resetMockBackend } from '@/lib/mock'
import { SettingsPage } from '@/pages/SettingsPage'
import { RemoteDevices } from '@/pages/settings/RemoteDevices'

describe('RemoteDevices', () => {
  beforeEach(() => {
    resetMockBackend()
  })

  it('is off by default, then enables, pairs, renders a QR and forgets a phone', async () => {
    const user = userEvent.setup()
    render(<RemoteDevices />)

    expect(await screen.findByText('Remote is off')).toBeInTheDocument()

    await user.click(screen.getByRole('switch', { name: 'Enable Remote' }))
    expect(await screen.findByText('Remote is on')).toBeInTheDocument()
    expect(screen.queryByText(/LAN only · not listening/)).not.toBeInTheDocument()

    // Pairing opens the same sheet the survey uses (F-08).
    await user.click(screen.getByRole('button', { name: 'Pair a phone' }))
    expect(await screen.findByTestId('phone-handoff-sheet')).toBeInTheDocument()
    const code = await screen.findByTestId('phone-handoff-code')
    expect(code).toHaveTextContent('428 137')
    expect(await screen.findByTestId('phone-handoff-countdown')).toHaveTextContent(/Expires in/)

    await waitFor(() => {
      expect(document.querySelector('[data-testid="phone-handoff-qr"] svg')).toBeTruthy()
    })
    await user.click(screen.getByRole('button', { name: 'Done' }))
    await waitFor(() => expect(screen.queryByTestId('phone-handoff-sheet')).not.toBeInTheDocument())

    expect(screen.getByText('Studio iPhone')).toBeInTheDocument()
    await user.click(screen.getByRole('button', { name: 'Forget Studio iPhone' }))
    await waitFor(() => expect(screen.queryByText('Studio iPhone')).not.toBeInTheDocument())
    expect(screen.getByText(/No phones paired yet/)).toBeInTheDocument()

    await user.click(screen.getByRole('switch', { name: 'Enable Remote' }))
    expect(await screen.findByText('Remote is off')).toBeInTheDocument()
    expect(screen.queryByTestId('phone-handoff-code')).not.toBeInTheDocument()
  })

  it('turns Remote on from the pairing sheet when it is off', async () => {
    const user = userEvent.setup()
    render(<RemoteDevices />)
    expect(await screen.findByText('Remote is off')).toBeInTheDocument()

    await user.click(screen.getByRole('button', { name: 'Pair a phone' }))
    expect(await screen.findByTestId('phone-handoff-code')).toHaveTextContent('428 137')
    await user.click(screen.getByRole('button', { name: 'Done' }))
    expect(await screen.findByText('Remote is on')).toBeInTheDocument()
  })

  it('is reachable from the Settings sub-navigation', () => {
    render(<SettingsPage initialSection="remote" />)
    expect(screen.getByTestId('settings-remote')).toBeInTheDocument()
    expect(screen.getByRole('button', { name: 'Remote devices' })).toHaveAttribute(
      'aria-current',
      'page',
    )
  })
})
