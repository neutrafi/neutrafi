import { invokeReal, isTauri } from './api'
import type { WindowChromeState } from './windowChrome'

export const WINDOW_CHROME_EVENT = 'window://chrome'

export async function getWindowChromeState(): Promise<WindowChromeState> {
  return invokeReal<WindowChromeState>('window_chrome_state')
}

export async function subscribeWindowChrome(
  onChange: (state: WindowChromeState) => void,
): Promise<() => void> {
  if (!isTauri) return () => {}
  try {
    const { listen } = await import('@tauri-apps/api/event')
    return await listen<WindowChromeState>(WINDOW_CHROME_EVENT, (event) => onChange(event.payload))
  } catch {
    return () => {}
  }
}
