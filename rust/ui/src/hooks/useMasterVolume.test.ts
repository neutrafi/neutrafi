import { act, renderHook, waitFor } from '@testing-library/react'
import { beforeEach, describe, expect, it, vi } from 'vitest'
import {
  getOutputsState,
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

vi.mock('@/lib/outputsApi', async (importOriginal) => ({
  playingGroup: (await importOriginal<typeof import('@/lib/outputsApi')>()).playingGroup,
  getOutputsState: vi.fn(),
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
    volumeLevel: 0.5,
    volumeWritable: true,
    ...overrides,
  }
}

function outputs(device: AudioDevice): OutputsState {
  return { devices: [device], groups: [], activeOutputId: device.id } as unknown as OutputsState
}

function change(overrides: Partial<VolumeChange> = {}): VolumeChange {
  return {
    level: 0.5,
    muted: false,
    path: 'usb',
    deviceName: 'Main Output',
    deviceId: 'out-main',
    adjustable: true,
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
  })

  it('names the output a level is for', async () => {
    const { result } = renderHook(() => useMasterVolume())

    await waitFor(() => expect(result.current.writable).toBe(true))
    expect(result.current.mode).toBe('hardware')
    expect(result.current.value).toBe(50)
    expect(result.current.reason).toBeNull()

    result.current.setValue(30)
    await waitFor(() => expect(setVolume).toHaveBeenCalledWith(0.3, 'out-main'))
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
    expect(setVolume).toHaveBeenLastCalledWith(0.3, 'out-main')
  })

  it('is off with the reason on an output nothing can change, and on again with audio', async () => {
    const idle = change({ level: 0.4, path: 'software', adjustable: false })
    vi.mocked(getOutputsState).mockResolvedValue(
      outputs(output({ volumeWritable: false, volume: 'read-only', volumeLevel: 0.9 })),
    )
    vi.mocked(getVolume).mockResolvedValue(idle)
    const { result } = renderHook(() => useMasterVolume())

    await waitFor(() => expect(result.current.loaded).toBe(true))
    expect(result.current.writable).toBe(false)
    expect(result.current.mode).toBe('software')
    expect(result.current.value).toBe(40)
    expect(result.current.reason).toBe(SOFTWARE_INACTIVE_REASON)

    // Neutrafi starts processing: the backend says so without a remount.
    act(() => emitVolume({ ...idle, adjustable: true }))
    expect(result.current.writable).toBe(true)
    expect(result.current.reason).toBeNull()
    act(() => result.current.setValue(70))
    await waitFor(() => expect(setVolume).toHaveBeenCalledWith(0.7, 'out-main'))
  })

  it('does not reload the outputs for every step of a group drag', async () => {
    vi.mocked(getVolume).mockResolvedValue(change({ path: 'software', deviceId: null }))
    const { result } = renderHook(() => useMasterVolume())
    await waitFor(() => expect(result.current.loaded).toBe(true))
    const loads = vi.mocked(getOutputsState).mock.calls.length

    for (const level of [0.4, 0.3, 0.2]) {
      act(() => emitVolume(change({ level, path: 'software', deviceId: null })))
    }
    expect(result.current.value).toBe(20)
    expect(getOutputsState).toHaveBeenCalledTimes(loads)
  })

  it('stays on the dragged value until a slow device has taken it', async () => {
    let finish: () => void = () => {}
    vi.mocked(setVolume).mockImplementation(
      (level) =>
        new Promise((resolve) => {
          finish = () => resolve(change({ level }))
        }),
    )
    const { result } = renderHook(() => useMasterVolume())
    await waitFor(() => expect(result.current.value).toBe(50))

    act(() => result.current.setValue(70))
    await act(() => new Promise((resolve) => setTimeout(resolve, 350)))
    expect(result.current.value).toBe(70)
    await act(async () => finish())
    await waitFor(() => expect(setVolume).toHaveBeenCalledTimes(1))
    expect(result.current.value).toBe(70)
  })

  it('drops a refusal when another output takes over', async () => {
    vi.mocked(setVolume).mockRejectedValue(new Error('device busy'))
    const { result } = renderHook(() => useMasterVolume())
    await waitFor(() => expect(result.current.writable).toBe(true))
    act(() => result.current.setValue(30))
    await waitFor(() => expect(result.current.writeError).toContain('device busy'))

    act(() => emitVolume(change({ deviceId: 'out-2' })))
    expect(result.current.writeError).toBeNull()
  })

  it('clears the reason while Neutrafi is processing audio', async () => {
    vi.mocked(getOutputsState).mockResolvedValue(
      outputs(output({ volumeWritable: false, volume: 'none', volumeLevel: null })),
    )
    vi.mocked(getVolume).mockResolvedValue(
      change({ level: 1, path: 'software', deviceName: 'Main Output', deviceId: 'out-main' }),
    )
    const { result } = renderHook(() => useMasterVolume())

    await waitFor(() => expect(result.current.writable).toBe(true))
    expect(result.current.mode).toBe('software')
    expect(result.current.value).toBe(100)
    expect(result.current.reason).toBeNull()
  })

  it('tells outputs that could not be read apart from no output', async () => {
    vi.mocked(getVolume).mockRejectedValue(new Error('busy'))
    vi.mocked(getOutputsState).mockRejectedValueOnce(new Error('busy'))
    const { result } = renderHook(() => useMasterVolume())

    await waitFor(() => expect(result.current.loaded).toBe(true))
    expect(result.current.outputError).toBe('busy')
    expect(result.current.reason).toBe("Couldn't load outputs. busy")
    expect(result.current.writable).toBe(false)

    act(() => emitDevice())
    await waitFor(() => expect(result.current.output?.name).toBe('Main Output'))
    expect(result.current.outputError).toBeNull()
    expect(result.current.writable).toBe(true)
  })

  it('keeps the knob usable when the volume cannot be read', async () => {
    vi.mocked(getOutputsState).mockResolvedValue(outputs(output({ volumeWritable: false })))
    vi.mocked(getVolume).mockRejectedValue(new Error('unavailable'))
    const { result } = renderHook(() => useMasterVolume())

    await waitFor(() => expect(result.current.writable).toBe(true))
    expect(result.current.mode).toBe('software')
    result.current.setValue(50)
    await waitFor(() => expect(setVolume).toHaveBeenCalledWith(0.5, null))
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
    await waitFor(() => expect(result.current.output?.name).toBe('Main Output'))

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
    await waitFor(() => expect(result.current.output?.name).toBe('HDMI Display Audio'))
    expect(result.current.value).toBe(20)

    act(() => result.current.setValue(55))
    await waitFor(() => expect(setVolume).toHaveBeenCalledWith(0.55, 'out-hdmi'))
  })

  it('reloads the output name on device://changed', async () => {
    const { result } = renderHook(() => useMasterVolume())
    await waitFor(() => expect(result.current.output?.name).toBe('Main Output'))
    const renamed = output({ id: 'out-main', name: 'Desk Speakers', volumeLevel: 0.5 })
    vi.mocked(getOutputsState).mockResolvedValue(outputs(renamed))
    act(() => emitDevice())
    await waitFor(() => expect(result.current.output?.name).toBe('Desk Speakers'))
  })

  it('keeps the optimistic value mid-drag and settles on what the device took', async () => {
    const { result } = renderHook(() => useMasterVolume())
    await waitFor(() => expect(result.current.value).toBe(50))

    await act(async () => result.current.setValue(70))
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

    await act(async () => result.current.setValue(70))
    const other = output({ id: 'out-2', name: 'Speakers', volumeLevel: 0.25 })
    vi.mocked(getOutputsState).mockResolvedValue(outputs(other))
    act(() => emitVolume(change({ level: 0.25, deviceName: 'Speakers', deviceId: 'out-2' })))
    await waitFor(() => expect(result.current.output?.name).toBe('Speakers'))
    await waitFor(() => expect(result.current.value).toBe(25))
  })

  it('sends no level of a drag to the output that takes over', async () => {
    let finish: () => void = () => {}
    vi.mocked(setVolume)
      // The backend answers with the output that is active.
      .mockResolvedValue(change({ level: 0.2, deviceId: 'out-2' }))
      .mockImplementationOnce(
        (level) => new Promise((resolve) => (finish = () => resolve(change({ level })))),
      )
    const { result } = renderHook(() => useMasterVolume())
    await waitFor(() => expect(result.current.value).toBe(50))
    act(() => result.current.setValue(70))
    // These wait behind the slow first write when the output changes.
    act(() => result.current.setValue(80))
    await act(() => new Promise((resolve) => setTimeout(resolve, 40)))
    act(() => emitVolume(change({ level: 0.2, deviceName: 'Speakers', deviceId: 'out-2' })))
    expect(result.current.value).toBe(20)
    expect(result.current.deviceId).toBe('out-2')
    await act(async () => finish())
    await act(() => new Promise((resolve) => setTimeout(resolve, 300)))
    expect(vi.mocked(setVolume).mock.calls.map(([, output]) => output)).not.toContain('out-2')
    expect(setVolume).toHaveBeenLastCalledWith(0.8, 'out-main')

    act(() => result.current.setValue(25))
    await waitFor(() => expect(setVolume).toHaveBeenLastCalledWith(0.25, 'out-2'))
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

    const group = { id: 'group-desk', name: 'Desk pair', playing: true }
    vi.mocked(getOutputsState).mockResolvedValue({
      ...outputs(output({})),
      groups: [group],
    } as unknown as OutputsState)
    act(() =>
      emitVolume(change({ level: 0.4375, path: 'software', deviceName: null, deviceId: null })),
    )
    expect(result.current.value).toBe(44)
    expect(result.current.mode).toBe('software')
    await waitFor(() => expect(result.current.output?.name).toBe('Desk pair'))
  })
})
