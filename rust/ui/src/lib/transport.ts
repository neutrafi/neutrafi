import { invoke } from '@tauri-apps/api/core'
import { listen } from '@tauri-apps/api/event'
import { mockInvoke } from './mock'

/** True inside the Tauri shell. Read once, when this module loads. */
export const isTauri = typeof window !== 'undefined' && '__TAURI_INTERNALS__' in window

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

// The mock has no event source, so subscriptions never fire in the browser.
const mockTransport: Transport = {
  invoke: (command, args) => mockInvoke(command, args),
  listen: async () => () => {},
}

export const transport: Transport = isTauri ? tauriTransport : mockTransport
