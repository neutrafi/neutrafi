/**
 * Small per-install UI preferences kept in the webview's local storage.
 * Every access is guarded: storage can be missing or blocked.
 */

export function readPref<T>(key: string, fallback: T): T {
  try {
    const raw = window.localStorage.getItem(key)
    return raw === null ? fallback : (JSON.parse(raw) as T)
  } catch {
    return fallback
  }
}

export function writePref<T>(key: string, value: T): void {
  try {
    window.localStorage.setItem(key, JSON.stringify(value))
  } catch {
    // Storage unavailable: the preference lasts for this session only.
  }
}

export type HudStyle = 'compact' | 'metered'

const HUD_KEY = 'neutrafi.hud.style.v1'

/** Decision 11: Compact bar is the default; Metered mini-card is opt-in. */
export function readHudStyle(): HudStyle {
  return readPref<HudStyle>(HUD_KEY, 'compact') === 'metered' ? 'metered' : 'compact'
}

export function writeHudStyle(style: HudStyle): void {
  writePref(HUD_KEY, style)
}
