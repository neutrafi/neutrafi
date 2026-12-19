import { useCallback, useEffect, useRef, useState } from 'react'
import {
  getOutputsState,
  getSoftwareVolume,
  setDeviceVolume,
  setSoftwareVolume,
  type AudioDevice,
} from '@/lib/outputsApi'
import { getVolume, subscribeVolumeChanges } from '@/lib/volumeApi'
import { VolumeThrottle } from '@/lib/volumeThrottle'

type MasterVolumeMode = 'hardware' | 'software'

export interface MasterVolume {
  /** 0–100, or null while loading or when the output reports no level. */
  value: number | null
  /** True once the state has loaded; the knob is always usable after that. */
  writable: boolean
  /** `hardware` drives the output's own volume; `software` drives Neutrafi's gain stage. */
  mode: MasterVolumeMode
  /** The backend's volume path (`usb`, `hardware`, `virtualMain` or `software`); `mode` until it reports one. */
  path: string
  device: AudioDevice | null
  /** Why the knob is limited right now, or null when it is live. */
  reason: string | null
  /** Why the last volume write was refused, or null after a write goes through. */
  writeError: string | null
  setValue: (percent: number) => void
}

export const SOFTWARE_INACTIVE_REASON =
  'Software volume applies while Neutrafi is processing audio.'

/**
 * The master knob drives the active output's own volume when the backend
 * reports a device path (`outputs_set_device_volume`). Otherwise it drives
 * Neutrafi's software volume (`software_volume_set`), which applies in the
 * tap path. `volume://changed` keeps it in step with the volume keys and
 * other windows.
 */
export function useMasterVolume(): MasterVolume {
  const [device, setDevice] = useState<AudioDevice | null>(null)
  const [loaded, setLoaded] = useState(false)
  const [softwareLevel, setSoftwareLevel] = useState(1)
  const [softwareActive, setSoftwareActive] = useState(false)
  const [draft, setDraft] = useState<number | null>(null)
  const [reportedPath, setReportedPath] = useState<string | null>(null)
  const [writeError, setWriteError] = useState<string | null>(null)
  const deviceIdRef = useRef<string | null>(null)
  const modeRef = useRef<MasterVolumeMode>('software')
  const throttleRef = useRef<VolumeThrottle | null>(null)
  const lastLocalRef = useRef(0)

  // The backend's path is the truth (a playing group uses software volume even
  // on a writable device); the device flag only covers the moment before it reports.
  const mode: MasterVolumeMode = reportedPath
    ? reportedPath === 'software'
      ? 'software'
      : 'hardware'
    : device?.volumeWritable
      ? 'hardware'
      : 'software'
  useEffect(() => {
    modeRef.current = mode
  }, [mode])

  useEffect(() => {
    let cancelled = false
    void Promise.all([
      getOutputsState(),
      getSoftwareVolume().catch(() => ({ level: 1, active: false })),
      getVolume().catch(() => null),
    ])
      .then(([state, software, volume]) => {
        if (cancelled) return
        if (volume) setReportedPath(volume.path)
        const active = state.devices.find((entry) => entry.id === state.activeOutputId) ?? null
        deviceIdRef.current = active?.id ?? null
        setDevice(active)
        setSoftwareLevel(software.level)
        setSoftwareActive(software.active)
        setLoaded(true)
      })
      .catch(() => {
        if (!cancelled) setLoaded(true)
      })
    let unlisten: (() => void) | undefined
    void subscribeVolumeChanges((change) => {
      setReportedPath(change.path)
      if (change.path === 'software') setSoftwareLevel(change.level)
      else
        setDevice((current) =>
          current ? { ...current, volumeLevel: change.level, muted: change.muted } : current,
        )
      // An echo of this knob's own drag must not snap it back mid-gesture.
      if (Date.now() - lastLocalRef.current > 250) setDraft(null)
    }).then((off) => {
      if (cancelled) off()
      else unlisten = off
    })
    return () => {
      cancelled = true
      unlisten?.()
      throttleRef.current?.cancel()
    }
  }, [])

  const setValue = useCallback((percent: number) => {
    lastLocalRef.current = Date.now()
    setDraft(percent)
    throttleRef.current ??= new VolumeThrottle({
      intervalMs: 30,
      commit: async (value) => {
        try {
          if (modeRef.current === 'software') {
            const next = await setSoftwareVolume(value / 100)
            setSoftwareLevel(next.level)
            setSoftwareActive(next.active)
            setWriteError(null)
            return
          }
          const id = deviceIdRef.current
          if (!id) return
          await setDeviceVolume(id, value)
          setWriteError(null)
        } catch (cause) {
          // The write was refused; fall back to the last reported level and say why.
          setDraft(null)
          setWriteError(
            `Couldn't change the volume. ${cause instanceof Error ? cause.message : String(cause)}`,
          )
        }
      },
    })
    throttleRef.current.push(percent)
  }, [])

  const reported =
    mode === 'software'
      ? Math.round(Math.max(0, Math.min(1, softwareLevel)) * 100)
      : device?.volumeLevel != null
        ? Math.round(Math.max(0, Math.min(1, device.volumeLevel)) * 100)
        : null

  let reason: string | null = null
  if (!loaded) reason = 'Reading the output volume…'
  else if (mode === 'software' && !softwareActive) reason = SOFTWARE_INACTIVE_REASON

  return {
    value: draft ?? reported,
    writable: loaded,
    mode,
    path: reportedPath ?? mode,
    device,
    reason,
    writeError,
    setValue,
  }
}
