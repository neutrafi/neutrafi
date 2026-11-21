import { useCallback, useEffect, useRef, useState } from 'react'
import { getOutputsState, setDeviceVolume, type AudioDevice } from '@/lib/outputsApi'
import { VolumeThrottle } from '@/lib/volumeThrottle'

export interface MasterVolume {
  /** 0–100, or null while loading or when the output reports no level. */
  value: number | null
  /** True when the active output accepts volume writes. */
  writable: boolean
  device: AudioDevice | null
  /** Why the knob is disabled, or null when it is live. */
  reason: string | null
  setValue: (percent: number) => void
}

/**
 * The master knob drives the active output device's own volume, the same
 * `outputs_set_device_volume` command the Outputs page uses. There is no
 * separate "master" level: when the device exposes none, the knob is disabled.
 */
export function useMasterVolume(): MasterVolume {
  const [device, setDevice] = useState<AudioDevice | null>(null)
  const [loaded, setLoaded] = useState(false)
  const [draft, setDraft] = useState<number | null>(null)
  const deviceIdRef = useRef<string | null>(null)
  const throttleRef = useRef<VolumeThrottle | null>(null)

  useEffect(() => {
    let cancelled = false
    void getOutputsState()
      .then((state) => {
        if (cancelled) return
        const active = state.devices.find((entry) => entry.id === state.activeOutputId) ?? null
        deviceIdRef.current = active?.id ?? null
        setDevice(active)
        setLoaded(true)
      })
      .catch(() => {
        if (!cancelled) setLoaded(true)
      })
    return () => {
      cancelled = true
      throttleRef.current?.cancel()
    }
  }, [])

  const setValue = useCallback((percent: number) => {
    setDraft(percent)
    throttleRef.current ??= new VolumeThrottle({
      intervalMs: 30,
      commit: async (value) => {
        const id = deviceIdRef.current
        if (!id) return
        try {
          await setDeviceVolume(id, value)
        } catch {
          // The device refused the write; fall back to the last reported level.
          setDraft(null)
        }
      },
    })
    throttleRef.current.push(percent)
  }, [])

  const reported =
    device?.volumeLevel != null
      ? Math.round(Math.max(0, Math.min(1, device.volumeLevel)) * 100)
      : null
  const writable = Boolean(device?.volumeWritable)
  let reason: string | null = null
  if (!loaded) reason = 'Reading the output volume…'
  else if (!device) reason = 'No active output.'
  else if (!writable)
    reason = `${device.name} has no hardware volume control. Use the device or system volume.`

  return { value: draft ?? reported, writable, device, reason, setValue }
}
