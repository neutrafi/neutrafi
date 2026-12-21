import { act, renderHook, waitFor } from '@testing-library/react'
import { beforeEach, describe, expect, it, vi } from 'vitest'
import {
  getOutputsState,
  getSoftwareVolume,
  subscribeDeviceChanges,
  type AudioDevice,
  type OutputsState,
} from '@/lib/outputsApi'
import {
  getVolume,
  setVolume,
  subscribeVolumeChanges,
  toggleMute,
  type VolumeChange,
} from '@/lib/volumeApi'
import { SOFTWARE_INACTIVE_REASON, useMasterVolume } from './useMasterVolume'

vi.mock('@/lib/volumeApi', () => ({
  getVolume: vi.fn(),
  setVolume: vi.fn(),
  subscribeVolumeChanges: vi.fn(),
  toggleMute: vi.fn(),
}))

vi.mock('@/lib/outputsApi', () => ({
  getOutputsState: vi.fn(),
  getSoftwareVolume: vi.fn(),
  subscribeDeviceChanges: vi.fn(),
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

function change(overrides: Partial<VolumeChange> = {}): VolumeChange {
  return {
    level: 0.5,
    muted: false,
    path: 'usb',
    deviceName: 'Main Output',
    deviceId: 'out-main',
    ...overrides,
  }
}

describe('useMasterVolume', () => {
  let emitVolume: (change: VolumeChange) => void = () => {}
  let emitDevice: () => void = () => {}

  beforeEach(() => {
    vi.mocked(subscribeVolumeChanges)
      .mockReset()
      .mockImplementation(async (onChange) => {
        emitVolume = onChange
        return () => {}
      })
    vi.mocked(subscribeDeviceChanges)
      .mockReset()
      .mockImplementation(async (onChange) => {
        emitDevice = onChange
        return () => {}
      })
    vi.mocked(getVolume).mockReset().mockResolvedValue(change())
    vi.mocked(setVolume)
      .mockReset()
      .mockImplementation(async (level) => change({ level }))
    vi.mocked(toggleMute)
      .mockReset()
      .mockImplementation(async () => change({ muted: false }))
    vi.mocked(getOutputsState)
      .mockReset()
      .mockResolvedValue(outputs(output({})))
    vi.mocked(getSoftwareVolume).mockReset().mockResolvedValue({ level: 1, active: true })
  })

  it('drives the active output through volume_set without a device id', async () => {
    const { result } = renderHook(() => useMasterVolume())

    await waitFor(() => expect(result.current.writable).toBe(true))
    expect(result.current.mode).toBe('hardware')
    expect(result.current.value).toBe(50)
    expect(result.current.reason).toBeNull()

    result.current.setValue(30)
    await waitFor(() => expect(setVolume).toHaveBeenCalledWith(0.3))
  })

  it('says why a refused volume write failed, and retries the same value', async () => {
    vi.mocked(setVolume)
      .mockRejectedValueOnce(new Error('device busy'))
      .mockImplementation(async (level) => change({ level }))
    const { result } = renderHook(() => useMasterVolume())

    await waitFor(() => expect(result.current.writable).toBe(true))
    result.current.setValue(30)
    await waitFor(() => expect(result.current.writeError).toContain('device busy'))

    result.current.setValue(30)
    await waitFor(() => expect(result.current.writeError).toBeNull())
    await waitFor(() => expect(setVolume).toHaveBeenCalledTimes(2))
    expect(setVolume).toHaveBeenLastCalledWith(0.3)
  })

  it('drives the software path through the same command and says why it is idle', async () => {
    vi.mocked(getOutputsState).mockResolvedValue(
      outputs(output({ volumeWritable: false, volume: 'read-only', volumeLevel: 0.9 })),
    )
    vi.mocked(getVolume).mockResolvedValue(
      change({ level: 0.4, path: 'software', deviceName: 'Main Output', deviceId: 'out-main' }),
    )
    vi.mocked(getSoftwareVolume).mockResolvedValue({ level: 0.4, active: false })
    const { result } = renderHook(() => useMasterVolume())

    await waitFor(() => expect(result.current.writable).toBe(true))
    expect(result.current.mode).toBe('software')
    expect(result.current.value).toBe(40)
    expect(result.current.reason).toBe(SOFTWARE_INACTIVE_REASON)

    act(() => result.current.setValue(70))
    await waitFor(() => expect(setVolume).toHaveBeenCalledWith(0.7))
  })

  it('clears the reason while Neutrafi is processing audio', async () => {
    vi.mocked(getOutputsState).mockResolvedValue(
      outputs(output({ volumeWritable: false, volume: 'none', volumeLevel: null })),
    )
    vi.mocked(getVolume).mockResolvedValue(
      change({ level: 1, path: 'software', deviceName: 'Main Output', deviceId: 'out-main' }),
    )
    vi.mocked(getSoftwareVolume).mockResolvedValue({ level: 1, active: true })
    const { result } = renderHook(() => useMasterVolume())

    await waitFor(() => expect(result.current.writable).toBe(true))
    expect(result.current.mode).toBe('software')
    expect(result.current.value).toBe(100)
    expect(result.current.reason).toBeNull()
  })

  it('keeps the knob usable when the volume cannot be read', async () => {
    vi.mocked(getOutputsState).mockResolvedValue(outputs(output({ volumeWritable: false })))
    vi.mocked(getVolume).mockRejectedValue(new Error('unavailable'))
    vi.mocked(getSoftwareVolume).mockRejectedValue(new Error('unavailable'))
    const { result } = renderHook(() => useMasterVolume())

    await waitFor(() => expect(result.current.writable).toBe(true))
    expect(result.current.mode).toBe('software')
    result.current.setValue(50)
    await waitFor(() => expect(setVolume).toHaveBeenCalledWith(0.5))
  })

  it('follows volume key changes from the backend', async () => {
    const { result } = renderHook(() => useMasterVolume())
    await waitFor(() => expect(result.current.value).toBe(50))
    await waitFor(() => expect(subscribeVolumeChanges).toHaveBeenCalled())

    act(() => emitVolume(change({ level: 0.5625, path: 'usb' })))
    expect(result.current.value).toBe(56)
    expect(result.current.path).toBe('usb')
  })

  it('reloads the output name and level after a system output switch', async () => {
    const { result } = renderHook(() => useMasterVolume())
    await waitFor(() => expect(result.current.device?.name).toBe('Main Output'))

    const hdmi = output({ id: 'out-hdmi', name: 'HDMI Display Audio', volumeLevel: 0.2 })
    vi.mocked(getOutputsState).mockResolvedValue(outputs(hdmi))
    act(() =>
      emitVolume(
        change({
          level: 0.2,
          path: 'hardware',
          deviceName: 'HDMI Display Audio',
          deviceId: 'out-hdmi',
        }),
      ),
    )
    await waitFor(() => expect(result.current.device?.name).toBe('HDMI Display Audio'))
    expect(result.current.value).toBe(20)

    act(() => result.current.setValue(55))
    await waitFor(() => expect(setVolume).toHaveBeenCalledWith(0.55))
  })

  it('reloads the output name on device://changed', async () => {
    const { result } = renderHook(() => useMasterVolume())
    await waitFor(() => expect(result.current.device?.name).toBe('Main Output'))
    const renamed = output({ id: 'out-main', name: 'Desk Speakers', volumeLevel: 0.5 })
    vi.mocked(getOutputsState).mockResolvedValue(outputs(renamed))
    act(() => emitDevice())
    await waitFor(() => expect(result.current.device?.name).toBe('Desk Speakers'))
  })

  it('keeps the optimistic value mid-drag and settles on what the device took', async () => {
    const { result } = renderHook(() => useMasterVolume())
    await waitFor(() => expect(result.current.value).toBe(50))

    act(() => result.current.setValue(70))
    expect(result.current.value).toBe(70)
    // The echo arrives right after the drag: the knob does not snap back yet.
    act(() => emitVolume(change({ level: 0.6 })))
    expect(result.current.value).toBe(70)
    // Once the gesture is over it settles on the level the device took.
    await waitFor(() => expect(result.current.value).toBe(60))
  })

  it('shows the new output level after a drag that ends with an output switch', async () => {
    const { result } = renderHook(() => useMasterVolume())
    await waitFor(() => expect(result.current.value).toBe(50))

    act(() => result.current.setValue(70))
    const other = output({ id: 'out-2', name: 'Speakers', volumeLevel: 0.25 })
    vi.mocked(getOutputsState).mockResolvedValue(outputs(other))
    act(() => emitVolume(change({ level: 0.25, deviceName: 'Speakers', deviceId: 'out-2' })))
    await waitFor(() => expect(result.current.device?.name).toBe('Speakers'))
    await waitFor(() => expect(result.current.value).toBe(25))
  })

  it('reports mute and unmutes with volume_toggle_mute', async () => {
    vi.mocked(getVolume).mockResolvedValue(change({ muted: true }))
    const { result } = renderHook(() => useMasterVolume())
    await waitFor(() => expect(result.current.muted).toBe(true))

    act(() => result.current.toggleMute())
    await waitFor(() => expect(toggleMute).toHaveBeenCalledTimes(1))
    await waitFor(() => expect(result.current.muted).toBe(false))
  })

  it('follows software volume changes for a group', async () => {
    const { result } = renderHook(() => useMasterVolume())
    await waitFor(() => expect(result.current.writable).toBe(true))
    await waitFor(() => expect(subscribeVolumeChanges).toHaveBeenCalled())

    act(() =>
      emitVolume(change({ level: 0.4375, path: 'software', deviceName: null, deviceId: null })),
    )
    expect(result.current.value).toBe(44)
    expect(result.current.mode).toBe('software')
  })
})
