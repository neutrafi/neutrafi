import { render, screen, waitFor, within } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { beforeEach, describe, expect, it } from 'vitest'
import { getConfig } from '@/lib/configApi'
import * as api from '@/lib/api'
import {
  mockSetRemoteError,
  resetMockBackend,
  simulateRemotePhoneJoin,
  simulateRemotePhoneLeave,
} from '@/lib/mock'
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

    await user.click(screen.getByRole('switch', { name: 'Remote' }))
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
    const confirm = await screen.findByTestId('remote-forget-confirm')
    expect(confirm).toHaveTextContent('Forget Studio iPhone?')
    expect(screen.getByText('Studio iPhone')).toBeInTheDocument()
    await user.click(within(confirm).getByRole('button', { name: 'Forget phone' }))
    await waitFor(() => expect(screen.queryByText('Studio iPhone')).not.toBeInTheDocument())
    expect(screen.getByText(/No phones paired yet/)).toBeInTheDocument()

    await user.click(screen.getByRole('switch', { name: 'Remote' }))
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

  it('remembers Remote from the switch and Pair a phone, not from a survey', async () => {
    const user = userEvent.setup()
    await api.remoteEnable()
    expect((await getConfig()).config.remote.enabled).toBe(false)

    render(<RemoteDevices />)
    await user.click(screen.getByRole('button', { name: 'Pair a phone' }))
    await screen.findByTestId('phone-handoff-code')
    await waitFor(async () => expect((await getConfig()).config.remote.enabled).toBe(true))
    await user.click(screen.getByRole('button', { name: 'Done' }))

    await user.click(screen.getByRole('switch', { name: 'Remote' }))
    await waitFor(async () => expect((await getConfig()).config.remote.enabled).toBe(false))
    await user.click(screen.getByRole('switch', { name: 'Remote' }))
    await waitFor(async () => expect((await getConfig()).config.remote.enabled).toBe(true))
    await user.click(screen.getByRole('switch', { name: 'Remote' }))
    await waitFor(async () => expect((await getConfig()).config.remote.enabled).toBe(false))
  })

  it('follows status, pairing, connections and forget while it stays open', async () => {
    render(<RemoteDevices />)
    expect(await screen.findByText('Remote is off')).toBeInTheDocument()
    expect(await screen.findByText('Studio iPhone')).toBeInTheDocument()

    await api.remoteEnable(true)
    expect(await screen.findByText('Remote is on')).toBeInTheDocument()

    await api.remoteSurveyStart('Room', 3, [0, 1], 'draft-live')
    simulateRemotePhoneJoin()
    expect(await screen.findByTestId('device-connected-dev_preview')).toBeInTheDocument()

    simulateRemotePhoneLeave()
    await waitFor(() =>
      expect(screen.queryByTestId('device-connected-dev_preview')).not.toBeInTheDocument(),
    )

    await api.remoteDevicesRevoke('dev_preview')
    expect(await screen.findByText(/No phones paired yet/)).toBeInTheDocument()
    expect(screen.queryByText('Studio iPhone')).not.toBeInTheDocument()
  })

  it('shows why Remote failed to start at launch', async () => {
    mockSetRemoteError('Address already in use (os error 98)')
    render(<RemoteDevices />)
    expect(await screen.findByTestId('remote-start-error')).toHaveTextContent(
      'Address already in use (os error 98)',
    )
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
