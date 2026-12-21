import { useCallback, useEffect, useRef, useState } from 'react'
import {
  getOutputsState,
  getSoftwareVolume,
  subscribeDeviceChanges,
  type AudioDevice,
} from '@/lib/outputsApi'
import {
  getVolume,
  setVolume,
  subscribeVolumeChanges,
  toggleMute as toggleMuteCommand,
  type VolumeChange,
} from '@/lib/volumeApi'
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
  /** Whether the active output is muted. */
  muted: boolean
  /** Why the last volume write was refused, or null after a write goes through. */
  writeError: string | null
  setValue: (percent: number) => void
  toggleMute: () => void
}

export const SOFTWARE_INACTIVE_REASON =
  "This output has no volume control while Neutrafi is out of the audio path. Use the app's volume or your amplifier."

/** Keep the optimistic knob value this long after the last local change. */
const SETTLE_AFTER_LOCAL_MS = 250

function percentOf(level: number): number {
  return Math.round(Math.max(0, Math.min(1, level)) * 100)
}

/**
 * The master knob drives the active output's volume through `volume_set`; the
 * backend chooses the output, so a switch can never write to the old device.
 * `volume_get` and `volume://changed` carry level, mute and path; the output's
 * name is reloaded when `deviceId` changes and on `device://changed`.
 */
export function useMasterVolume(): MasterVolume {
  const [device, setDevice] = useState<AudioDevice | null>(null)
  const [loaded, setLoaded] = useState(false)
  const [level, setLevel] = useState<number | null>(null)
  const [muted, setMuted] = useState(false)
  const [softwareActive, setSoftwareActive] = useState(false)
  const [draft, setDraft] = useState<number | null>(null)
  const [reportedPath, setReportedPath] = useState<string | null>(null)
  const [writeError, setWriteError] = useState<string | null>(null)
  const deviceIdRef = useRef<string | null>(null)
  const throttleRef = useRef<VolumeThrottle | null>(null)
  const lastLocalRef = useRef(0)
  const settleTimerRef = useRef<ReturnType<typeof setTimeout> | null>(null)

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
    let cancelled = false
    const loadDevice = async () => {
      try {
        const state = await getOutputsState()
        if (cancelled) return
        const active = state.devices.find((entry) => entry.id === state.activeOutputId) ?? null
        if (active?.id) deviceIdRef.current = active.id
        setDevice(active)
      } catch {
        // Keep the last known output name when the list cannot be read.
      }
    }
    const adopt = (change: VolumeChange) => {
      setReportedPath(change.path)
      setLevel(change.level)
      setMuted(change.muted)
      if (change.deviceId !== deviceIdRef.current) {
        deviceIdRef.current = change.deviceId
        void loadDevice()
      }
      // An echo of this knob's own drag must not snap it back mid-gesture.
      if (Date.now() - lastLocalRef.current > SETTLE_AFTER_LOCAL_MS) setDraft(null)
    }
    void Promise.all([
      loadDevice(),
      getSoftwareVolume().catch(() => ({ level: 1, active: false })),
      getVolume().catch(() => null),
    ]).then(([, software, volume]) => {
      if (cancelled) return
      setSoftwareActive(software.active)
      if (volume) adopt(volume)
      setLoaded(true)
    })
    let unlistenVolume: (() => void) | undefined
    let unlistenDevice: (() => void) | undefined
    void subscribeVolumeChanges((change) => {
      if (!cancelled) adopt(change)
    }).then((off) => {
      if (cancelled) off()
      else unlistenVolume = off
    })
    void subscribeDeviceChanges(() => {
      if (!cancelled) void loadDevice()
    }).then((off) => {
      if (cancelled) off()
      else unlistenDevice = off
    })
    return () => {
      cancelled = true
      unlistenVolume?.()
      unlistenDevice?.()
      throttleRef.current?.cancel()
      if (settleTimerRef.current !== null) clearTimeout(settleTimerRef.current)
    }
  }, [])

  const setValue = useCallback((percent: number) => {
    lastLocalRef.current = Date.now()
    setDraft(percent)
    if (settleTimerRef.current !== null) clearTimeout(settleTimerRef.current)
    settleTimerRef.current = setTimeout(() => {
      settleTimerRef.current = null
      setDraft(null)
    }, SETTLE_AFTER_LOCAL_MS)
    throttleRef.current ??= new VolumeThrottle({
      intervalMs: 30,
      commit: async (value) => {
        try {
          await setVolume(value / 100)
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

  const toggleMute = useCallback(() => {
    void toggleMuteCommand().then(
      (change) => {
        if (!change) return
        setReportedPath(change.path)
        setLevel(change.level)
        setMuted(change.muted)
        setWriteError(null)
      },
      (cause: unknown) => {
        setWriteError(
          `Couldn't change mute. ${cause instanceof Error ? cause.message : String(cause)}`,
        )
      },
    )
  }, [])

  const reported =
    level !== null
      ? percentOf(level)
      : mode === 'hardware' && device?.volumeLevel != null
        ? percentOf(device.volumeLevel)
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
    muted,
    writeError,
    setValue,
    toggleMute,
  }
}
