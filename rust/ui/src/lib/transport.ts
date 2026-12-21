import { invoke } from '@tauri-apps/api/core'
import { listen } from '@tauri-apps/api/event'
import { isTauri } from './shell'
import { mockInvoke, mockListen } from './mock'

export { isTauri } from './shell'

/**
 * The only way the UI reaches its backend. One transport is chosen at
 * start-up: the Tauri shell, or the browser mock. API modules call it and
 * never choose between real and mock themselves.
 */
export interface Transport {
  invoke<T>(command: string, args?: Record<string, unknown>): Promise<T>
  /** Subscribe to a backend event. Resolves to the unsubscribe function. */
  listen<T>(event: string, onEvent: (payload: T) => void): Promise<() => void>
}

const tauriTransport: Transport = {
  invoke: (command, args) => invoke(command, args),
  listen: <T>(event: string, onEvent: (payload: T) => void) =>
    listen<T>(event, (e) => onEvent(e.payload)),
}

// The browser mock emits the same events for its simulated Remote changes.
const mockTransport: Transport = {
  invoke: (command, args) => mockInvoke(command, args),
  listen: async <T>(event: string, onEvent: (payload: T) => void) =>
    mockListen(event, (payload) => onEvent(payload as T)),
}

export const transport: Transport = isTauri ? tauriTransport : mockTransport
