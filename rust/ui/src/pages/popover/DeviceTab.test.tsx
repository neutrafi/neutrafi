import { fireEvent, render, screen, waitFor } from '@testing-library/react'
import { beforeEach, describe, expect, it, vi } from 'vitest'
import { getOutputsState, resetOutputsMock } from '@/lib/outputsApi'
import { openMain } from '@/popover/trayApi'
import type { AudioStatus } from '@/types'
import { DeviceTab, formatLine } from './DeviceTab'

vi.mock('@/popover/trayApi', async (importOriginal) => ({
  ...(await importOriginal<typeof import('@/popover/trayApi')>()),
  openMain: vi.fn().mockResolvedValue(undefined),
}))

const stopped: AudioStatus = { running: false, sampleRate: 0, bufferFrames: 0, message: '' }

describe('Device tab', () => {
  beforeEach(() => {
    resetOutputsMock()
    vi.mocked(openMain).mockClear()
  })

  it('selects another connected output from the output list', async () => {
    render(<DeviceTab audio={stopped} />)
    const select = await screen.findByLabelText('Output')
    const before = await getOutputsState()
    const other = before.devices.find(
      (device) =>
        device.kind === 'output' && device.connected && device.id !== before.activeOutputId,
    )
    if (!other) throw new Error('the mock backend needs a second connected output')
    fireEvent.change(select, { target: { value: other.id } })
    await waitFor(async () => expect((await getOutputsState()).activeOutputId).toBe(other.id))
    await waitFor(() => expect(select).toHaveValue(other.id))
    expect(screen.getByRole('status')).toHaveTextContent(`Default output is now ${other.name}.`)
  })

  it('Format… opens the main window on the Outputs page', async () => {
    render(<DeviceTab audio={stopped} />)
    fireEvent.click(await screen.findByRole('button', { name: 'Format…' }))
    expect(openMain).toHaveBeenCalledWith('outputs')
  })

  it('names the rate and the buffer only while they are known', () => {
    expect(formatLine(48000, 256, 48000)).toBe('48 kHz · buffer 256 frames (5.3 ms)')
    expect(formatLine(44100, null, null)).toBe('44.1 kHz')
    expect(formatLine(null, 256, null)).toBe('buffer 256 frames')
    expect(formatLine(null, null, null)).toBe('Format not reported yet')
  })
})
