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
