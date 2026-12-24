import { resetOutputsMock } from '@/lib/mock'
import { fireEvent, render, screen, waitFor, within } from '@testing-library/react'
import { beforeEach, describe, expect, it, vi } from 'vitest'
import * as outputsApi from '@/lib/outputsApi'
import { getOutputsState } from '@/lib/outputsApi'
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
    expect(screen.getByText(`Default output is now ${other.name}.`)).toBeVisible()
  })

  it('says why the outputs could not be read', async () => {
    const read = vi
      .spyOn(outputsApi, 'getOutputsState')
      .mockRejectedValueOnce(new Error('The audio service does not answer.'))
    render(<DeviceTab audio={stopped} />)
    expect(await screen.findByRole('alert')).toHaveTextContent(
      "Couldn't load outputs. The audio service does not answer.",
    )
    read.mockRestore()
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

  it('changes the sample rate after asking, and shows the old one until then', async () => {
    render(<DeviceTab audio={stopped} />)
    const rate = await screen.findByRole('combobox', { name: 'Sample rate' })
    expect(rate).toHaveValue('48000')
    fireEvent.change(rate, { target: { value: '96000' } })
    const dialog = await screen.findByTestId('sample-rate-dialog')
    expect(rate).toHaveValue('48000')
    fireEvent.click(within(dialog).getByRole('button', { name: 'Change' }))
    await waitFor(() => expect(rate).toHaveValue('96000'))
    expect(screen.queryByTestId('sample-rate-dialog')).toBeNull()
    expect(screen.getByRole('status')).toHaveTextContent('Main Output is now 96.0 kHz.')
  })

  it('changes the buffer at once and the bit depth after asking', async () => {
    render(<DeviceTab audio={stopped} />)
    const buffer = await screen.findByRole('combobox', { name: 'Buffer' })
    expect(buffer).toHaveDisplayValue('256 frames (5.3 ms)')
    fireEvent.change(buffer, { target: { value: '512' } })
    await waitFor(() => expect(buffer).toHaveDisplayValue('512 frames (10.7 ms)'))

    const depth = screen.getByRole('combobox', { name: 'Bit depth' })
    fireEvent.change(depth, { target: { value: '16' } })
    const dialog = await screen.findByTestId('bit-depth-dialog')
    fireEvent.click(within(dialog).getByRole('button', { name: 'Change' }))
    await waitFor(() => expect(depth).toHaveDisplayValue('16-bit'))
  })

  it('locks the format during a measurement and says why once', async () => {
    resetOutputsMock('mac', 'survey')
    render(<DeviceTab audio={stopped} />)
    for (const name of ['Sample rate', 'Buffer', 'Bit depth']) {
      expect(await screen.findByRole('combobox', { name })).toBeDisabled()
    }
    expect(screen.getByText('Finish or exit the measurement first.')).toBeVisible()
  })

  it('on Windows, Format… opens the main window on the Outputs page', async () => {
    resetOutputsMock('win')
    render(<DeviceTab audio={stopped} />)
    fireEvent.click(await screen.findByRole('button', { name: 'Format…' }))
    expect(openMain).toHaveBeenCalledWith('outputs')
    expect(screen.getByTestId('device-format')).toHaveTextContent('48 kHz')
    expect(screen.queryByRole('combobox', { name: 'Sample rate' })).toBeNull()
  })

  it('names the rate and the buffer only while they are known', () => {
    expect(formatLine(48000, 256, 48000)).toBe('48 kHz · buffer 256 frames (5.3 ms)')
    expect(formatLine(44100, null, null)).toBe('44.1 kHz')
    expect(formatLine(null, 256, null)).toBe('buffer 256 frames')
    expect(formatLine(null, null, null)).toBe('Format not reported yet')
  })
})
