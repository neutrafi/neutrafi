/**
 * Sends errors the web UI catches to the desktop log through `log_ui_error`.
 * Rust caps the size and the rate of reports, so this side only sends them.
 */
import { call } from './api'

type UiErrorKind = 'boundary' | 'error' | 'rejection'

export interface UiErrorReport {
  kind: UiErrorKind
  message: string
  stack?: string
  source?: string
}

/** A short text for any thrown value. */
export function describeError(error: unknown): string {
  if (error instanceof Error) return error.message || error.name
  if (typeof error === 'string') return error
  try {
    return JSON.stringify(error) ?? String(error)
  } catch {
    return String(error)
  }
}

/** Fire and forget: a failed send must never throw back into the UI. */
export function reportUiError(report: UiErrorReport): void {
  call('log_ui_error', { report }).catch(() => undefined)
}

/** Report uncaught exceptions and unhandled promise rejections for one window. */
export function installUiErrorHandlers(target: Window = window): void {
  target.addEventListener('error', (event: ErrorEvent) => {
    const error = event.error as unknown
    reportUiError({
      kind: 'error',
      message: error === undefined ? event.message || 'Unknown error' : describeError(error),
      stack: error instanceof Error ? error.stack : undefined,
      source: event.filename ? `${event.filename}:${event.lineno}:${event.colno}` : undefined,
    })
  })
  target.addEventListener('unhandledrejection', (event: Event) => {
    const reason = (event as Event & { reason?: unknown }).reason
    reportUiError({
      kind: 'rejection',
      message: describeError(reason),
      stack: reason instanceof Error ? reason.stack : undefined,
    })
  })
}
