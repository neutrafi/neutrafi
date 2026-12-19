/**
 * Hold-to-bypass gesture rules (glossary: hold longer than 600 ms to latch).
 * A short hold restores Correction on release. A longer hold latches: the
 * bypass stays on after release, and the next press releases it. The protocol
 * has no latch message, so the phone only decides when to send
 * `bypass_release`; the desktop keeps a hold until it is released.
 */
export const LATCH_MS = 600

export interface BypassGesture {
  /** When the current press began, or null when no press is down. */
  holdStart: number | null
  /** The bypass stays on after the press ended; the next press releases it. */
  latched: boolean
}

export const initialBypassGesture: BypassGesture = { holdStart: null, latched: false }

export type BypassCommand = 'hold' | 'release' | null

/** A press began: a latched bypass is released by this press; otherwise a hold starts. */
export function bypassPressIn(
  state: BypassGesture,
  now: number,
): { state: BypassGesture; send: BypassCommand } {
  if (state.latched) return { state: initialBypassGesture, send: 'release' }
  return { state: { holdStart: now, latched: false }, send: 'hold' }
}

/** The press ended: a short hold releases, a long one latches. */
export function bypassPressOut(
  state: BypassGesture,
  now: number,
): { state: BypassGesture; send: BypassCommand } {
  if (state.holdStart === null) return { state, send: null }
  if (now - state.holdStart > LATCH_MS) {
    return { state: { holdStart: null, latched: true }, send: null }
  }
  return { state: initialBypassGesture, send: 'release' }
}

/** Screen-reader activate: one activation bypasses and latches, the next releases. */
export function bypassActivate(state: BypassGesture): {
  state: BypassGesture
  send: BypassCommand
} {
  if (state.latched) return { state: initialBypassGesture, send: 'release' }
  return { state: { holdStart: null, latched: true }, send: 'hold' }
}
