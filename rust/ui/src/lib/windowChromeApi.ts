import { call, subscribe } from './api'
import type { WindowChromeState } from './windowChrome'

const WINDOW_CHROME_EVENT = 'window://chrome'

export async function getWindowChromeState(): Promise<WindowChromeState> {
  return call<WindowChromeState>('window_chrome_state')
}

export async function subscribeWindowChrome(
  onChange: (state: WindowChromeState) => void,
): Promise<() => void> {
  try {
    return await subscribe<WindowChromeState>(WINDOW_CHROME_EVENT, onChange)
  } catch {
    return () => {}
  }
}
