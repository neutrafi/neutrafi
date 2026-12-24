import { act, fireEvent, render, screen, waitFor, within } from '@testing-library/react'
import { beforeEach, describe, expect, it, vi } from 'vitest'
import { resetOutputsMock } from '@/lib/mock'
import type { OutputsState } from '@/lib/outputsApi'
import * as outputsApi from '@/lib/outputsApi'
import { OutputsPage } from './OutputsPage'
import { RoutesView } from './RoutesView'

describe('RoutesView compare pair', () => {
  beforeEach(() => {
    resetOutputsMock('mac', 'default')
  })

  it('keeps an unchecked compare route unchecked after leaving and returning to the view', async () => {
    render(<OutputsPage />)
    fireEvent.click(await screen.findByRole('button', { name: 'Routes & Compare' }))
    const main = await screen.findByRole('checkbox', { name: 'Main Monitors' })
    expect(main).toBeChecked()
    fireEvent.click(main)
    expect(main).not.toBeChecked()

    fireEvent.click(screen.getByRole('button', { name: 'Devices' }))
    fireEvent.click(screen.getByRole('button', { name: 'Routes & Compare' }))
    expect(await screen.findByRole('checkbox', { name: 'Main Monitors' })).not.toBeChecked()
  })

  it('ignores the answer to the first of two quick clicks', async () => {
    const answers: Array<() => void> = []
    const realSet = outputsApi.setComparePair
    const setPair = vi.spyOn(outputsApi, 'setComparePair').mockImplementation(async (ids) => {
      const saved = await realSet(ids)
      return new Promise<OutputsState>((resolve) => answers.push(() => resolve(saved)))
    })
    render(<OutputsPage />)
    fireEvent.click(await screen.findByRole('button', { name: 'Routes & Compare' }))
    const [first, second] = (await screen.findAllByRole('checkbox', { checked: true })).slice(0, 2)
    fireEvent.click(first)
    fireEvent.click(second)
    await waitFor(() => expect(answers).toHaveLength(2))
    await act(async () => answers[0]())
    expect(second).not.toBeChecked()
    await act(async () => answers[1]())
    expect(first).not.toBeChecked()
    expect(second).not.toBeChecked()
    setPair.mockRestore()
  })

  it('says on Windows when an output has too many channels for a route to work', async () => {
    const editor = async (platform: 'win' | 'mac', channels: number) => {
      resetOutputsMock(platform, 'default')
      const state = await outputsApi.getOutputsState()
      state.devices.find((device) => device.id === 'out-main')!.channels = channels
      const { unmount } = render(<RoutesView state={state} onState={vi.fn()} onNotice={vi.fn()} />)
      fireEvent.click(screen.getByRole('button', { name: 'Edit Main Monitors' }))
      const warned = screen.queryByText(/This route has no effect/) !== null
      unmount()
      return warned
    }
    expect(await editor('win', 16)).toBe(true)
    expect(await editor('win', 8)).toBe(false)
    expect(await editor('mac', 16)).toBe(false)
  })

  it('says why a route needs a rebind: the device is gone, or it lacks the outputs', async () => {
    const reason = async (connected: boolean) => {
      resetOutputsMock('mac', 'default')
      const state = await outputsApi.getOutputsState()
      Object.assign(
        state.devices.find((device) => device.id === 'out-main')!,
        {
          name: 'Studio DAC',
          connected,
          channels: 2,
        },
      )
      state.routes.find((route) => route.id === 'route-near')!.unavailable = true
      const onNotice = vi.fn()
      const { unmount } = render(<RoutesView state={state} onState={vi.fn()} onNotice={onNotice} />)
      fireEvent.click(screen.getByRole('button', { name: 'Rebind Nearfields' }))
      const text = screen.getByTestId('rebind-dialog').textContent
      fireEvent.click(screen.getByRole('button', { name: 'Apply without output' }))
      unmount()
      return `${text} ${onNotice.mock.lastCall}`
    }
    const gone = await reason(false)
    expect(gone).toContain('That device isn’t connected.')
    expect(gone).toContain('until the device returns.')
    const smaller = await reason(true)
    expect(smaller).toContain('used Studio DAC · outputs 3–4. That device has 2 outputs now.')
    expect(smaller).toContain('until the device has outputs 3–4 again.')
    expect(smaller).not.toContain('isn’t connected')
  })

  it('does not call an unavailable route in use or the pair ready', async () => {
    resetOutputsMock('mac', 'missing')
    render(<OutputsPage />)
    fireEvent.click(await screen.findByRole('button', { name: 'Routes & Compare' }))
    const row = await screen.findByTestId('route-row-route-main')
    expect(row).toHaveTextContent('Unavailable')
    expect(row).not.toHaveTextContent('In use')
    expect(screen.getByText(/Main Monitors unavailable · Compare not ready/)).toBeInTheDocument()
    expect(screen.getByRole('button', { name: 'Switch' })).toBeDisabled()
  })

  it('offers no Delete while a route is made', async () => {
    render(<OutputsPage />)
    fireEvent.click(await screen.findByRole('button', { name: 'Routes & Compare' }))
    fireEvent.click(await screen.findByRole('button', { name: 'New route' }))
    expect(screen.getByRole('dialog', { name: 'New route' })).toBeVisible()
    expect(screen.queryByRole('button', { name: 'Delete route' })).not.toBeInTheDocument()
  })

  it('rebinds a route to the channels it shows', async () => {
    resetOutputsMock('mac', 'missing')
    render(<OutputsPage />)
    fireEvent.click(await screen.findByRole('button', { name: 'Routes & Compare' }))
    // Outputs 3–4 do not exist on the two-channel device that is suggested.
    fireEvent.click(await screen.findByRole('button', { name: 'Rebind Nearfields' }))
    const dialog = screen.getByRole('dialog')
    expect(dialog).toHaveTextContent(/· outputs 1–2/)
    fireEvent.click(within(dialog).getByRole('button', { name: 'Use this output' }))
    await waitFor(() =>
      expect(screen.getByTestId('route-row-route-near')).toHaveTextContent('Outputs 1–2'),
    )
  })

  it('keeps names in any script apart from the words and numbers beside them', async () => {
    const names = (dialog: HTMLElement) =>
      [...dialog.querySelectorAll('bdi')].map((name) => name.textContent)
    render(<OutputsPage />)
    fireEvent.click(await screen.findByRole('button', { name: 'Routes & Compare' }))
    fireEvent.click(await screen.findByRole('button', { name: 'Edit Nearfields' }))
    expect(names(await screen.findByRole('dialog'))).toEqual(['Nearfields', 'Main Output'])
    fireEvent.click(screen.getByRole('button', { name: 'Cancel' }))
    fireEvent.click(screen.getByRole('button', { name: 'Groups' }))
    fireEvent.click(await screen.findByRole('button', { name: 'New group' }))
    expect(names(await screen.findByRole('dialog'))).toContain('Main Output')
  })

  it('says why a route of an unplugged device cannot be saved, and takes another one', async () => {
    const state = await outputsApi.getOutputsState()
    // The desktop leaves an unplugged device out of the list.
    state.devices = state.devices.filter((device) => device.id === 'out-builtin')
    const save = vi.spyOn(outputsApi, 'saveRoute').mockResolvedValue(state)
    render(<RoutesView state={state} onState={vi.fn()} onNotice={vi.fn()} />)
    fireEvent.click(screen.getByRole('button', { name: 'Edit Nearfields' }))
    const device = screen.getByRole('combobox', { name: 'Device' })
    expect(device).toHaveDisplayValue('Missing device · not connected')
    expect(screen.getByRole('combobox', { name: 'Channels L' })).toHaveDisplayValue('3')
    expect(screen.getByText('Choose a connected output.')).toBeInTheDocument()
    expect(screen.getByRole('button', { name: 'Save' })).toBeDisabled()

    fireEvent.change(device, { target: { value: 'out-builtin' } })
    expect(screen.queryByText('Choose a connected output.')).not.toBeInTheDocument()
    fireEvent.click(screen.getByRole('button', { name: 'Save' }))
    await waitFor(() =>
      expect(save).toHaveBeenCalledWith(expect.objectContaining({ deviceId: 'out-builtin' })),
    )
    save.mockRestore()
  })

  it('reports a refused route where the other notices appear', async () => {
    const use = vi
      .spyOn(outputsApi, 'setActiveRoute')
      .mockRejectedValue(new Error('That output is disconnected.'))
    const onNotice = vi.fn()
    const state = await outputsApi.getOutputsState()
    render(<RoutesView state={state} onState={vi.fn()} onNotice={onNotice} />)
    fireEvent.click(screen.getAllByRole('button', { name: 'Use' })[0])
    await waitFor(() => expect(onNotice).toHaveBeenCalledWith('That output is disconnected.'))
    use.mockRestore()
  })
})
