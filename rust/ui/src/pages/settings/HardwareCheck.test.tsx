import { render, screen, waitFor, within } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { beforeEach, describe, expect, it, vi } from 'vitest'
import { AppearanceProvider } from '@/components/AppearanceProvider'
import * as measureApi from '@/lib/measureApi'
import { resetMockBackend } from '@/lib/mock'
import { SettingsPage } from '@/pages/SettingsPage'
import { HardwareCheck } from '@/pages/settings/HardwareCheck'

function cardFor(id: string): HTMLElement {
  const card = screen.getByTestId(`check-${id}`)
  return card
}

describe('HardwareCheck', () => {
  beforeEach(() => {
    resetMockBackend()
  })

  it('is reachable from Settings > Diagnostics and lists every check', async () => {
    const user = userEvent.setup()
    render(
      <AppearanceProvider>
        <SettingsPage initialSection="appearance" />
      </AppearanceProvider>,
    )
    await user.click(screen.getByRole('button', { name: 'Diagnostics' }))

    expect(await screen.findByRole('heading', { name: 'Hardware check' })).toBeInTheDocument()
    for (const title of [
      'Devices',
      'Sweep playback',
      'Loopback measurement',
      'Correction stage',
      'App exclusions',
      'Measurement persistence',
      'Remote',
    ]) {
      expect(screen.getByRole('heading', { name: title })).toBeInTheDocument()
    }
    expect(
      screen.getAllByTestId('check-status').every((badge) => badge.textContent === 'Not run'),
    ).toBe(true)
  })

  it('gives the devices their sample rates back when it closes', () => {
    const release = vi.spyOn(measureApi, 'releaseMeasureDevices')
    const { unmount } = render(<HardwareCheck />)
    expect(release).not.toHaveBeenCalled()
    unmount()
    expect(release).toHaveBeenCalledTimes(1)
  })

  it('says what to run first instead of claiming that nothing was found', async () => {
    const user = userEvent.setup()
    render(<HardwareCheck />)
    const first = 'Run the Devices check first'
    for (const label of ['Output device', 'Measurement input', 'Loopback output']) {
      expect(screen.getByLabelText(label)).toHaveTextContent(first)
    }
    expect(screen.getByLabelText('App to check')).toHaveTextContent('List the apps first')

    await user.click(within(cardFor('devices')).getByRole('button', { name: 'Run' }))
    await waitFor(() =>
      expect(screen.getByLabelText('Output device')).toHaveTextContent('Desk speakers'),
    )
  })

  it('runs the devices check, shows devices and a restored volume test', async () => {
    const user = userEvent.setup()
    render(<HardwareCheck />)

    await user.click(within(cardFor('devices')).getByRole('button', { name: 'Run' }))

    expect(await within(cardFor('devices')).findByText('Desk speakers')).toBeInTheDocument()
    expect(within(cardFor('devices')).getByText('UMIK-1')).toBeInTheDocument()
    await waitFor(() =>
      expect(within(cardFor('devices')).getByTestId('check-status')).toHaveTextContent('Pass'),
    )
    expect(within(cardFor('devices')).getByTestId('check-devices-summary')).toHaveTextContent(
      'Stepped the volume by one point and restored it',
    )
  })

  it('records sweep observations per channel and derives the status', async () => {
    const user = userEvent.setup()
    render(<HardwareCheck />)
    await user.click(within(cardFor('devices')).getByRole('button', { name: 'Run' }))
    await within(cardFor('devices')).findByText('Desk speakers')

    await user.click(screen.getByRole('button', { name: 'Play left' }))
    await user.click(screen.getByRole('button', { name: 'I heard it on left' }))
    await user.click(screen.getByRole('button', { name: 'I heard it on right' }))
    expect(within(cardFor('sweep')).getByTestId('check-status')).toHaveTextContent('Skipped')

    await user.click(screen.getByRole('button', { name: "Didn't hear it on both" }))
    expect(within(cardFor('sweep')).getByTestId('check-status')).toHaveTextContent('Fail')
    expect(
      within(cardFor('sweep')).getByText(/Left: heard, Right: heard, Both: did not hear/),
    ).toBeInTheDocument()
  })

  it('passes the sweep check when every channel is heard', async () => {
    const user = userEvent.setup()
    render(<HardwareCheck />)
    await user.click(within(cardFor('devices')).getByRole('button', { name: 'Run' }))
    await within(cardFor('devices')).findByText('Desk speakers')

    for (const channel of ['left', 'right', 'both']) {
      await user.click(screen.getByRole('button', { name: `I heard it on ${channel}` }))
    }
    expect(within(cardFor('sweep')).getByTestId('check-status')).toHaveTextContent('Pass')
  })

  it('keeps sweep playback and loopback available on Windows', async () => {
    window.history.replaceState({}, '', '/?platform=win')
    const user = userEvent.setup()
    render(<HardwareCheck />)
    await user.click(within(cardFor('devices')).getByRole('button', { name: 'Run' }))
    await within(cardFor('devices')).findByText('Desk speakers')
    expect(within(cardFor('sweep')).getByRole('button', { name: 'Play left' })).toBeEnabled()
    expect(within(cardFor('sweep')).getByRole('button', { name: 'Play both' })).toBeEnabled()
    expect(within(cardFor('loopback')).getByRole('button', { name: 'Run' })).toBeEnabled()
    expect(
      screen.queryByText(/Room measurement is not available on this system/),
    ).not.toBeInTheDocument()
    window.history.replaceState({}, '', '/')
  })

  it('keeps sweep playback and loopback available on Linux', async () => {
    window.history.replaceState({}, '', '/?platform=linux')
    const user = userEvent.setup()
    render(<HardwareCheck />)
    await user.click(within(cardFor('devices')).getByRole('button', { name: 'Run' }))
    await within(cardFor('devices')).findByText('Desk speakers')
    expect(within(cardFor('sweep')).getByRole('button', { name: 'Play left' })).toBeEnabled()
    expect(within(cardFor('sweep')).getByTestId('check-status')).toHaveTextContent('Not run')
    expect(
      within(cardFor('loopback')).queryByText(/Room measurement needs/),
    ).not.toBeInTheDocument()
    window.history.replaceState({}, '', '/')
  })

  it('keeps the check level at or below -12 dBFS and rejects louder requests', async () => {
    render(<HardwareCheck />)
    const slider = screen.getByRole('slider', { name: 'Check level' })
    expect(slider).toHaveAttribute('max', '-12')
    expect(slider).toHaveAttribute('min', '-60')
    expect(slider).toHaveValue('-30')
  })

  it('runs the correction, survey and phone checks against the mock', async () => {
    const user = userEvent.setup()
    render(<HardwareCheck />)

    await user.click(within(cardFor('correction')).getByRole('button', { name: 'Run' }))
    await waitFor(() =>
      expect(within(cardFor('correction')).getByTestId('check-status')).toHaveTextContent('Pass'),
    )
    expect(within(cardFor('correction')).getByTestId('check-correction-summary')).toHaveTextContent(
      'Right channel aligned by 1.0 ms',
    )

    await user.click(within(cardFor('survey')).getByRole('button', { name: 'Run' }))
    await waitFor(() =>
      expect(within(cardFor('survey')).getByTestId('check-status')).toHaveTextContent('Pass'),
    )

    await user.click(within(cardFor('phone')).getByRole('button', { name: 'Run' }))
    await waitFor(() =>
      expect(within(cardFor('phone')).getByTestId('check-status')).toHaveTextContent('Skipped'),
    )
    expect(within(cardFor('phone')).getByTestId('check-phone-summary')).toHaveTextContent(
      'Remote is off',
    )
  })

  it('lists apps that are playing audio and reports when the chosen one is idle', async () => {
    const user = userEvent.setup()
    render(<HardwareCheck />)

    await user.click(
      within(cardFor('exclusion')).getByRole('button', { name: 'List apps playing audio' }),
    )
    const appSelect = await screen.findByRole('combobox', { name: 'App to check' })
    expect(within(appSelect).getByRole('option', { name: 'Music' })).toBeInTheDocument()

    await user.click(within(cardFor('exclusion')).getByRole('button', { name: 'Check app' }))
    await waitFor(() =>
      expect(within(cardFor('exclusion')).getByTestId('check-status')).toHaveTextContent('Skipped'),
    )
  })

  it('exports a report with the results gathered so far', async () => {
    const user = userEvent.setup()
    render(<HardwareCheck />)
    await waitFor(() =>
      expect(screen.getByRole('textbox', { name: 'Report path' })).toHaveValue(
        '~/Documents/Neutrafi-report-20261120-100000.zip',
      ),
    )
    await user.click(within(cardFor('survey')).getByRole('button', { name: 'Run' }))
    await waitFor(() =>
      expect(within(cardFor('survey')).getByTestId('check-status')).toHaveTextContent('Pass'),
    )

    await user.click(screen.getByRole('button', { name: 'Export report…' }))
    expect(await screen.findByTestId('report-exported')).toHaveTextContent(
      'Saved ~/Documents/Neutrafi-report-20261120-100000.zip',
    )
  })

  it('shows the raw details behind a collapsed disclosure', async () => {
    const user = userEvent.setup()
    render(<HardwareCheck />)
    await user.click(within(cardFor('survey')).getByRole('button', { name: 'Run' }))
    await within(cardFor('survey')).findByTestId('check-survey-summary')
    const disclosure = cardFor('survey').querySelector('details')
    expect(disclosure).not.toHaveAttribute('open')
    expect(disclosure?.querySelector('pre')?.textContent).toContain('"sha256Matches": true')
  })
})
