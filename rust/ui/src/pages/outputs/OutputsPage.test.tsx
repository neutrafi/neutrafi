import { act, fireEvent, render, screen, waitFor } from '@testing-library/react'
import { beforeEach, describe, expect, it, vi } from 'vitest'
import * as outputsApi from '@/lib/outputsApi'
import { subscribeVolumeChanges, type VolumeChange } from '@/lib/volumeApi'
import { OutputsPage } from './OutputsPage'

vi.mock('@/lib/volumeApi', async (importOriginal) => ({
  ...(await importOriginal<typeof import('@/lib/volumeApi')>()),
  subscribeVolumeChanges: vi.fn(),
}))

describe('Outputs page', () => {
  const listeners = new Set<(change: VolumeChange) => void>()
  const changeVolume = (change: VolumeChange) => listeners.forEach((listener) => listener(change))

  beforeEach(() => {
    vi.restoreAllMocks()
    listeners.clear()
    vi.mocked(subscribeVolumeChanges).mockImplementation((listener) => {
      listeners.add(listener)
      return Promise.resolve(() => {})
    })
  })

  it('does not say a scan is complete when the outputs could not be read', async () => {
    render(<OutputsPage />)
    const scan = await screen.findByRole('button', { name: 'Scan again' })
    vi.spyOn(outputsApi, 'getOutputsState').mockRejectedValue(new Error('no sound server'))
    fireEvent.click(scan)
    expect(await screen.findByRole('alert')).toHaveTextContent('no sound server')
    await act(async () => {})
    expect(screen.queryByText(/Scan complete/)).not.toBeInTheDocument()
  })

  it.each([
    { muteWritable: false, button: 'Mute' },
    { muteWritable: true, button: 'Unmute' },
  ])(
    'keeps a software level off the row of an output without its own volume (own mute: $muteWritable)',
    async ({ muteWritable, button }) => {
      const state = await outputsApi.getOutputsState()
      const device = state.devices.find((entry) => entry.id === state.activeOutputId)
      if (!device) throw new Error('no active output')
      Object.assign(device, {
        volume: 'none',
        volumeLevel: null,
        volumeWritable: false,
        muted: false,
        muteWritable,
      })
      vi.spyOn(outputsApi, 'getOutputsState').mockResolvedValue(state)
      render(<OutputsPage />)
      const slider = await waitFor(() =>
        screen.getByRole('slider', { name: `${device.name} volume`, hidden: true }),
      )
      const before = (slider as HTMLInputElement).value
      act(() =>
        changeVolume({
          level: 0.4,
          muted: true,
          path: 'software',
          deviceName: device.name,
          deviceId: device.id,
          adjustable: true,
        }),
      )
      expect(slider).toHaveValue(before)
      expect(
        screen.getByRole('button', { name: `${button} ${device.name}`, hidden: true }),
      ).toBeInTheDocument()
    },
  )
})
