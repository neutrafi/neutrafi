/**
 * True inside the Tauri shell. This module imports nothing, so it is ready
 * before any cycle through the transport can read it at load time.
 */
export const isTauri = typeof window !== 'undefined' && '__TAURI_INTERNALS__' in window
