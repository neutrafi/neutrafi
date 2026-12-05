import { useEffect, useSyncExternalStore } from 'react'
import { onTrayEvent, TRAY_EVENTS } from '@/popover/trayApi'

/**
 * Output clip latch from the desktop (`audio://clip`): true for about 2 s
 * after the live output last reached 0 dBFS. Module-level so every surface in
 * a window shares one listener. Always false in the browser preview.
 */
let clipped = false
let listening = false
const listeners = new Set<() => void>()

function subscribe(listener: () => void) {
  listeners.add(listener)
  return () => {
    listeners.delete(listener)
  }
}

export function useClipped(): boolean {
  const value = useSyncExternalStore(subscribe, () => clipped)
  useEffect(() => {
    if (listening) return
    listening = true
    void onTrayEvent<boolean>(TRAY_EVENTS.clip, (next) => {
      clipped = next === true
      listeners.forEach((listener) => listener())
    })
  }, [])
  return value
}
