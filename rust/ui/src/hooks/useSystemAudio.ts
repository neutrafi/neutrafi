import { useCallback, useEffect, useSyncExternalStore } from 'react'
import * as api from '../lib/api'
import type { AudioStatus } from '../types'

/**
 * Shared system-audio path state. The path is part of the single Correction
 * model: the Home Correction switch starts it and the Sound page re-applies
 * EQ edits to it. Module-level so every surface sees the same status.
 */
interface AudioSnapshot {
  audio: AudioStatus
  busy: boolean
  error: string | null
}

let snapshot: AudioSnapshot = {
  audio: { running: false, sampleRate: 0, bufferFrames: 0, message: 'Preview only' },
  busy: false,
  error: null,
}
let loaded = false
const listeners = new Set<() => void>()
const FAULT_POLL_MS = 2000

function publish(patch: Partial<AudioSnapshot>) {
  snapshot = { ...snapshot, ...patch }
  listeners.forEach((listener) => listener())
}

function subscribe(listener: () => void) {
  listeners.add(listener)
  return () => {
    listeners.delete(listener)
  }
}

async function run(action: () => Promise<AudioStatus>): Promise<void> {
  if (snapshot.busy) return
  publish({ busy: true, error: null })
  try {
    publish({ audio: await action() })
  } catch (cause) {
    publish({ error: cause instanceof Error ? cause.message : String(cause) })
  } finally {
    publish({ busy: false })
  }
}

function refreshStatus(): Promise<void> {
  return api
    .audioStatus()
    .then((audio) => {
      // The backend keeps the reason, so a start that no window asked for shows it too.
      const { startError = snapshot.error } = audio
      publish({ audio, error: startError })
    })
    .catch(() => {
      // Older backends have no audio_status; stay in preview.
    })
}

export function useSystemAudio() {
  const current = useSyncExternalStore(subscribe, () => snapshot)

  useEffect(() => {
    void refreshStatus()
    if (loaded) return
    loaded = true
    // The tray menu and other windows start and stop the tap too; the desktop
    // emits this event after every change so all surfaces converge.
    void (async () => {
      try {
        await api.subscribe('audio://changed', () => void refreshStatus())
        // The Windows effect state and external setup follow device changes too.
        await api.subscribe('device://changed', () => void refreshStatus())
      } catch {
        // Browser preview and the mock backend have no Tauri event bridge.
      }
    })()
    // A callback fault sets a flag without emitting an event, and a start can
    // turn into waiting for macOS, so re-read the status meanwhile.
    window.setInterval(() => {
      if (snapshot.audio.running || snapshot.audio.starting) void refreshStatus()
    }, FAULT_POLL_MS)
  }, [])

  const start = useCallback(() => run(api.startAudio), [])
  const stop = useCallback(() => run(api.stopAudio), [])
  const restart = useCallback(async () => {
    if (snapshot.audio.running) await run(api.restartAudio)
  }, [])

  const busy = current.busy || current.audio.starting === true
  return { ...current, busy, start, stop, restart }
}
