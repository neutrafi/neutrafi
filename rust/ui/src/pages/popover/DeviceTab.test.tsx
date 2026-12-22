import { resetOutputsMock } from '@/lib/mock'
import { fireEvent, render, screen, waitFor } from '@testing-library/react'
import { beforeEach, describe, expect, it, vi } from 'vitest'
import * as outputsApi from '@/lib/outputsApi'
import { getOutputFormat, getOutputsState } from '@/lib/outputsApi'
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
    // Nothing more: no engine fades when the output changes.
    expect(screen.getByRole('status').textContent).toBe(`Default output is now ${other.name}.`)
  })

  it('shows a playing group, and any output can be picked instead', async () => {
    const before = await getOutputsState()
    const group = {
      id: 'group-desk',
      name: 'Desk pair',
      sampleRate: 48_000,
      destinations: [],
      playing: true,
    }
    vi.spyOn(outputsApi, 'getOutputsState').mockResolvedValue({ ...before, groups: [group] })
    const select = vi.spyOn(outputsApi, 'selectOutput').mockResolvedValue(before)
    render(<DeviceTab audio={stopped} />)
    const list = await screen.findByLabelText('Output')
    expect(list).toHaveValue('group-desk')
    expect(list).toHaveDisplayValue('Desk pair')
    fireEvent.change(list, { target: { value: before.activeOutputId } })
    await waitFor(() => expect(list).toHaveValue(before.activeOutputId))
    expect(select).toHaveBeenCalledWith(before.activeOutputId)
    vi.restoreAllMocks()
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

  it('names the bit depth next to the rate, and leaves it out when unknown', () => {
    expect(formatLine(48000, 256, 48000, 24)).toBe('48 kHz · 24-bit · buffer 256 frames (5.3 ms)')
    expect(formatLine(48000, null, null, null)).toBe('48 kHz')
    expect(formatLine(null, null, null, 16)).toBe('16-bit')
  })

  it('reads the bit depth of the active output', async () => {
    render(<DeviceTab audio={stopped} />)
    const state = await getOutputsState()
    const format = await getOutputFormat(state.activeOutputId ?? '')
    const expected = formatLine(
      state.devices.find((device) => device.id === state.activeOutputId)?.sampleRate ?? null,
      null,
      null,
      format.bitDepth,
    )
    await waitFor(() => expect(screen.getByTestId('device-format')).toHaveTextContent(expected))
  })
})
