import { useCallback, useEffect, useRef, useState } from 'react'
import {
  getOutputsState,
  playingGroup,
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

/** The device or the playing group the knob drives; a group has no volume of its own. */
type MasterOutput = Pick<AudioDevice, 'id' | 'name' | 'volumeWritable' | 'volumeLevel'>

export interface MasterVolume {
  /** 0–100, or null while loading or when the output reports no level. */
  value: number | null
  /** True once the output's state was read (or could not be read). */
  loaded: boolean
  /** Whether a change can be heard; `reason` says why not. */
  writable: boolean
  /** `hardware` drives the output's own volume; `software` drives Neutrafi's gain stage. */
  mode: MasterVolumeMode
  /** The backend's volume path (`usb`, `hardware`, `virtualMain` or `software`); `mode` until it reports one. */
  path: string
  output: MasterOutput | null
  /** Why the outputs could not be read, or null. `output` is then the last one known. */
  outputError: string | null
  /** The output `value` belongs to: a drag of the knob must end when it changes. */
  deviceId: string | null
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

function failure(what: string, cause: unknown): string {
  return `Couldn't change ${what}. ${cause instanceof Error ? cause.message : String(cause)}`
}

/**
 * The master knob drives the active output's volume through `volume_set`; the
 * backend chooses the output, so a switch can never write to the old device.
 * Each level names the output it is for, so none reaches the new one either.
 * `volume_get` and `volume://changed` carry everything but the device record,
 * which is reloaded when `deviceId` changes and on `device://changed`.
 */
export function useMasterVolume(): MasterVolume {
  const [output, setOutput] = useState<MasterOutput | null>(null)
  const [outputError, setOutputError] = useState<string | null>(null)
  const [loaded, setLoaded] = useState(false)
  const [volume, setReported] = useState<VolumeChange | null>(null)
  const [draft, setDraft] = useState<number | null>(null)
  const [writeError, setWriteError] = useState<string | null>(null)
  /** The output of the last report; undefined before the first one. */
  const deviceIdRef = useRef<string | null | undefined>(undefined)
  const loadRef = useRef(0)
  /** Reports adopted so far: a command's answer is old news once an event came after it. */
  const reportsRef = useRef(0)
  const throttleRef = useRef<VolumeThrottle | null>(null)
  const settleTimerRef = useRef<ReturnType<typeof setTimeout> | null>(null)

  // The backend's path is the truth (a playing group uses software volume even
  // on a writable device); the device flag only covers the moment before it reports.
  const software = volume ? volume.path === 'software' : !output?.volumeWritable
  const mode: MasterVolumeMode = software ? 'software' : 'hardware'

  const loadDevice = useCallback(async () => {
    const load = ++loadRef.current
    try {
      const state = await getOutputsState()
      // A slower, older answer must not bring the previous output back.
      if (load !== loadRef.current) return
      setOutput(
        playingGroup(state) ??
          state.devices.find((entry) => entry.id === state.activeOutputId) ??
          null,
      )
      setOutputError(null)
    } catch (cause) {
      // Keep the last known output when the list cannot be read.
      if (load === loadRef.current) {
        setOutputError(cause instanceof Error ? cause.message : String(cause))
      }
    }
  }, [])

  const adopt = useCallback(
    (change: VolumeChange) => {
      const previous = deviceIdRef.current
      deviceIdRef.current = change.deviceId
      reportsRef.current += 1
      setReported(change)
      if (previous !== undefined && previous !== change.deviceId) {
        // A refusal belongs to the output that refused, and a level to its own output.
        setWriteError(null)
        setDraft(null)
        throttleRef.current?.cancel()
        throttleRef.current = null
        void loadDevice()
      }
    },
    [loadDevice],
  )

  useEffect(() => {
    let cancelled = false
    const unlisten: (() => void)[] = []
    const keep = (off: () => void) => {
      if (cancelled) off()
      else unlisten.push(off)
    }
    void subscribeVolumeChanges((change) => {
      if (!cancelled) adopt(change)
    }).then(keep)
    void subscribeDeviceChanges(() => {
      if (!cancelled) void loadDevice()
    }).then(keep)
    void getVolume()
      .catch(() => null)
      .then(async (first) => {
        if (cancelled) return
        // A change that arrived meanwhile is newer than this first read.
        if (first && deviceIdRef.current === undefined) adopt(first)
        await loadDevice()
        if (!cancelled) setLoaded(true)
      })
    return () => {
      cancelled = true
      loadRef.current += 1
      for (const off of unlisten) off()
      throttleRef.current?.cancel()
      if (settleTimerRef.current !== null) clearTimeout(settleTimerRef.current)
    }
  }, [adopt, loadDevice])

  const setValue = useCallback(
    (percent: number) => {
      setDraft(percent)
      const deviceId = deviceIdRef.current ?? null
      const throttle = (throttleRef.current ??= new VolumeThrottle({
        intervalMs: 30,
        commit: async (value) => {
          try {
            const reports = reportsRef.current
            const taken = await setVolume(value / 100, deviceId)
            if (reports === reportsRef.current) adopt(taken)
            setWriteError(null)
          } catch (cause) {
            // The write was refused; fall back to the last reported level and say why.
            setDraft(null)
            setWriteError(failure('the volume', cause))
          }
        },
      }))
      throttle.push(percent)
      // An echo of this knob's own drag must not move it mid-gesture: the knob
      // settles on the reported level once the drag rests and its writes are done.
      if (settleTimerRef.current !== null) clearTimeout(settleTimerRef.current)
      const settle = setTimeout(() => {
        void throttle.flush().then(() => {
          if (settleTimerRef.current === settle) setDraft(null)
        })
      }, SETTLE_AFTER_LOCAL_MS)
      settleTimerRef.current = settle
    },
    [adopt],
  )

  const toggleMute = useCallback(() => {
    const reports = reportsRef.current
    void toggleMuteCommand().then(
      (change) => {
        if (reports === reportsRef.current) adopt(change)
        setWriteError(null)
      },
      (cause: unknown) => setWriteError(failure('mute', cause)),
    )
  }, [adopt])

  const level = volume?.level ?? (software ? null : output?.volumeLevel) ?? null
  const adjustable = volume?.adjustable ?? true

  let reason: string | null = null
  if (!loaded) reason = 'Reading the output volume…'
  else if (!volume && outputError) reason = `Couldn't load outputs. ${outputError}`
  else if (!adjustable) reason = SOFTWARE_INACTIVE_REASON

  return {
    value: draft ?? (level === null ? null : percentOf(level)),
    loaded,
    writable: reason === null,
    mode,
    path: volume?.path ?? mode,
    output,
    outputError,
    deviceId: volume?.deviceId ?? null,
    reason,
    muted: volume?.muted ?? false,
    writeError,
    setValue,
    toggleMute,
  }
}
