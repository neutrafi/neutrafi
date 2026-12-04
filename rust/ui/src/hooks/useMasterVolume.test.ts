import { act, renderHook, waitFor } from '@testing-library/react'
import { beforeEach, describe, expect, it, vi } from 'vitest'
import {
  getOutputsState,
  getSoftwareVolume,
  setDeviceVolume,
  setSoftwareVolume,
  type AudioDevice,
  type OutputsState,
} from '@/lib/outputsApi'
import { SOFTWARE_INACTIVE_REASON, useMasterVolume } from './useMasterVolume'

vi.mock('@/lib/outputsApi', () => ({
  getOutputsState: vi.fn(),
  getSoftwareVolume: vi.fn(),
  setDeviceVolume: vi.fn(),
  setSoftwareVolume: vi.fn(),
}))

function output(overrides: Partial<AudioDevice>): AudioDevice {
  return {
    id: 'out-main',
    name: 'Main Output',
    kind: 'output',
    transport: 'usb',
    sampleRate: 48_000,
    volume: 'hardware',
    connected: true,
    channels: 2,
    defaultProfileId: null,
    volumeLevel: 0.5,
    volumeWritable: true,
    ...overrides,
  }
}

function outputs(device: AudioDevice): OutputsState {
  return { devices: [device], activeOutputId: device.id } as unknown as OutputsState
}

describe('useMasterVolume', () => {
  beforeEach(() => {
    vi.mocked(getOutputsState).mockReset()
    vi.mocked(getSoftwareVolume).mockReset()
    vi.mocked(setDeviceVolume)
      .mockReset()
      .mockResolvedValue({} as OutputsState)
    vi.mocked(setSoftwareVolume).mockReset()
  })

  it('drives the device volume when the output is writable', async () => {
    vi.mocked(getOutputsState).mockResolvedValue(outputs(output({})))
    vi.mocked(getSoftwareVolume).mockResolvedValue({ level: 0.2, active: true })
    const { result } = renderHook(() => useMasterVolume())

    await waitFor(() => expect(result.current.writable).toBe(true))
    expect(result.current.mode).toBe('hardware')
    expect(result.current.value).toBe(50)
    expect(result.current.reason).toBeNull()

    result.current.setValue(30)
    await waitFor(() => expect(setDeviceVolume).toHaveBeenCalledWith('out-main', 30))
    expect(setSoftwareVolume).not.toHaveBeenCalled()
  })

  it('drives the software volume when the output has no hardware level', async () => {
    vi.mocked(getOutputsState).mockResolvedValue(
      outputs(output({ volumeWritable: false, volume: 'read-only', volumeLevel: 0.9 })),
    )
    vi.mocked(getSoftwareVolume).mockResolvedValue({ level: 0.4, active: false })
    vi.mocked(setSoftwareVolume).mockResolvedValue({ level: 0.7, active: false })
    const { result } = renderHook(() => useMasterVolume())

    await waitFor(() => expect(result.current.writable).toBe(true))
    expect(result.current.mode).toBe('software')
    expect(result.current.value).toBe(40)
    expect(result.current.reason).toBe(SOFTWARE_INACTIVE_REASON)

    act(() => result.current.setValue(70))
    await waitFor(() => expect(setSoftwareVolume).toHaveBeenCalledWith(0.7))
    expect(setDeviceVolume).not.toHaveBeenCalled()
    await waitFor(() => expect(result.current.value).toBe(70))
  })

  it('clears the reason while Neutrafi is processing audio', async () => {
    vi.mocked(getOutputsState).mockResolvedValue(
      outputs(output({ volumeWritable: false, volume: 'none', volumeLevel: null })),
    )
    vi.mocked(getSoftwareVolume).mockResolvedValue({ level: 1, active: true })
    const { result } = renderHook(() => useMasterVolume())

    await waitFor(() => expect(result.current.writable).toBe(true))
    expect(result.current.mode).toBe('software')
    expect(result.current.value).toBe(100)
    expect(result.current.reason).toBeNull()
  })

  it('keeps the knob usable when the software volume cannot be read', async () => {
    vi.mocked(getOutputsState).mockResolvedValue(outputs(output({ volumeWritable: false })))
    vi.mocked(getSoftwareVolume).mockRejectedValue(new Error('unavailable'))
    const { result } = renderHook(() => useMasterVolume())

    await waitFor(() => expect(result.current.writable).toBe(true))
    expect(result.current.mode).toBe('software')
    expect(result.current.value).toBe(100)
  })
})
