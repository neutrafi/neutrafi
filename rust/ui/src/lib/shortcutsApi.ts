import { call, isTauri } from './api'

export interface ShortcutEntry {
  keys: string
  command: string
  trigger: string
  error: string | null
}

export interface ShortcutsState {
  supported: boolean
  reason: string | null
  shortcuts: ShortcutEntry[]
}

export const SHORTCUTS_EVENT = 'shortcuts://changed'

export function getShortcutsState(): Promise<ShortcutsState> {
  return call<ShortcutsState>('shortcuts_state')
}

export function setShortcutsPaused(paused: boolean): Promise<void> {
  return call<void>('shortcuts_pause', { paused })
}

export async function subscribeShortcutsChanges(
  onChange: (state: ShortcutsState) => void,
): Promise<() => void> {
  if (!isTauri) return () => {}
  try {
    const { listen } = await import('@tauri-apps/api/event')
    return await listen<ShortcutsState>(SHORTCUTS_EVENT, (event) => onChange(event.payload))
  } catch {
    return () => {}
  }
}
