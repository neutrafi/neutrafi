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
import { getVolume, subscribeVolumeChanges, type VolumeChange } from '@/lib/volumeApi'
import { SOFTWARE_INACTIVE_REASON, useMasterVolume } from './useMasterVolume'

vi.mock('@/lib/volumeApi', () => ({ getVolume: vi.fn(), subscribeVolumeChanges: vi.fn() }))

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
  let emit: (change: VolumeChange) => void = () => {}

  beforeEach(() => {
    vi.mocked(subscribeVolumeChanges)
      .mockReset()
      .mockImplementation(async (onChange) => {
        emit = onChange
        return () => {}
      })
    vi.mocked(getVolume).mockReset().mockResolvedValue(null)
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

  it('says why a refused volume write failed, and clears it after the next write', async () => {
    vi.mocked(getOutputsState).mockResolvedValue(outputs(output({})))
    vi.mocked(getSoftwareVolume).mockResolvedValue({ level: 0.2, active: true })
    vi.mocked(setDeviceVolume)
      .mockRejectedValueOnce(new Error('device busy'))
      .mockResolvedValue(outputs(output({ volumeLevel: 0.4 })))
    const { result } = renderHook(() => useMasterVolume())

    await waitFor(() => expect(result.current.writable).toBe(true))
    result.current.setValue(30)
    await waitFor(() => expect(result.current.writeError).toContain('device busy'))

    result.current.setValue(40)
    await waitFor(() => expect(result.current.writeError).toBeNull())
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

  it('follows volume key changes from the backend', async () => {
    vi.mocked(getOutputsState).mockResolvedValue(outputs(output({})))
    vi.mocked(getSoftwareVolume).mockResolvedValue({ level: 1, active: true })
    const { result } = renderHook(() => useMasterVolume())
    await waitFor(() => expect(result.current.value).toBe(50))
    await waitFor(() => expect(subscribeVolumeChanges).toHaveBeenCalled())

    expect(result.current.path).toBe('hardware')
    act(() => emit({ level: 0.5625, muted: false, path: 'usb', deviceName: 'Main Output' }))
    expect(result.current.value).toBe(56)
    expect(result.current.path).toBe('usb')
  })

  it('reports the backend volume path once it is known', async () => {
    vi.mocked(getOutputsState).mockResolvedValue(outputs(output({})))
    vi.mocked(getSoftwareVolume).mockResolvedValue({ level: 1, active: true })
    vi.mocked(getVolume).mockResolvedValue({
      level: 0.5,
      muted: false,
      path: 'usb',
      deviceName: 'Main Output',
    })
    const { result } = renderHook(() => useMasterVolume())
    await waitFor(() => expect(result.current.writable).toBe(true))
    expect(result.current.mode).toBe('hardware')
    expect(result.current.path).toBe('usb')
  })

  it('drives the software volume while the backend reports the software path', async () => {
    // A playing group: the active device is writable, but the backend routes the knob to software.
    vi.mocked(getOutputsState).mockResolvedValue(outputs(output({})))
    vi.mocked(getSoftwareVolume).mockResolvedValue({ level: 0.6, active: true })
    vi.mocked(getVolume).mockResolvedValue({
      level: 0.6,
      muted: false,
      path: 'software',
      deviceName: null,
    })
    vi.mocked(setSoftwareVolume).mockResolvedValue({ level: 0.3, active: true })
    const { result } = renderHook(() => useMasterVolume())

    await waitFor(() => expect(result.current.writable).toBe(true))
    expect(result.current.mode).toBe('software')
    expect(result.current.value).toBe(60)

    act(() => result.current.setValue(30))
    await waitFor(() => expect(setSoftwareVolume).toHaveBeenCalledWith(0.3))
    expect(setDeviceVolume).not.toHaveBeenCalled()
  })

  it('follows software volume changes', async () => {
    vi.mocked(getOutputsState).mockResolvedValue(outputs(output({ volumeWritable: false })))
    vi.mocked(getSoftwareVolume).mockResolvedValue({ level: 0.5, active: true })
    const { result } = renderHook(() => useMasterVolume())
    await waitFor(() => expect(result.current.value).toBe(50))
    await waitFor(() => expect(subscribeVolumeChanges).toHaveBeenCalled())

    act(() => emit({ level: 0.4375, muted: false, path: 'software', deviceName: null }))
    expect(result.current.value).toBe(44)
  })
})
