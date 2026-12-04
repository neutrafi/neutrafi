import { useEffect, useSyncExternalStore } from 'react'
import * as api from '../lib/api'
import { IDLE_CHECK } from '../lib/check'
import type { CheckSettings, CheckSnapshot } from '../types'

/**
 * Shared Check-stage state. Module-level so the header pill and the Check
 * pages see the same override. The desktop is the source of truth: every
 * surface refetches on `check://changed`, and on `audio://changed` because
 * stopping processing ends the override.
 */
let snapshot: CheckSnapshot = { settings: IDLE_CHECK, active: false, live: false, matchDb: 0 }
let generation = 0
const listeners = new Set<() => void>()

function publish(next: CheckSnapshot) {
  snapshot = next
  listeners.forEach((listener) => listener())
}

function subscribe(listener: () => void) {
  listeners.add(listener)
  return () => {
    listeners.delete(listener)
  }
}

function refresh(): Promise<void> {
  const request = ++generation
  return api.checkGet().then(
    (next) => {
      if (request === generation) publish(next)
    },
    () => {
      // Older backends have no Check stage; stay on the plain path.
    },
  )
}

/** Ask the stage to play `settings`. Rejects with the backend error. */
async function setCheck(settings: CheckSettings): Promise<CheckSnapshot> {
  const request = ++generation
  const active = settings.mix !== 'stereo' || settings.offsetDb !== 0 || settings.device !== null
  publish({ ...snapshot, settings, active })
  try {
    const next = await api.checkSet(settings)
    if (request === generation) publish(next)
    return next
  } catch (error) {
    void refresh()
    throw error
  }
}

async function clearCheck(): Promise<void> {
  const request = ++generation
  try {
    const next = await api.checkClear()
    if (request === generation) publish(next)
  } catch {
    void refresh()
  }
}

export function useCheck() {
  const current = useSyncExternalStore(subscribe, () => snapshot)

  useEffect(() => {
    void refresh()
    let disposed = false
    const offs: Array<() => void> = []
    void (async () => {
      try {
        const { listen } = await import('@tauri-apps/api/event')
        for (const event of ['check://changed', 'audio://changed']) {
          const off = await listen(event, () => void refresh())
          if (disposed) off()
          else offs.push(off)
        }
      } catch {
        // Browser preview and the mock backend have no Tauri event bridge.
      }
    })()
    return () => {
      disposed = true
      offs.forEach((off) => off())
    }
  }, [])

  return { ...current, set: setCheck, clear: clearCheck }
}
