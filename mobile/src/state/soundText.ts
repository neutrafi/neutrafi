import type { State } from '../protocol/types'

/** Windows: audio runs, but the effect that corrects it does not. */
const FAULTS = ['refused', 'fault', 'not_loaded']

/**
 * The desktop's text about the state, if the phone should show it. The one for
 * `stopped` speaks of a preview, which only the desktop has.
 */
export function effectNote(state: State): string | null {
  return state.effectState === 'stopped' ? null : (state.effectMessage ?? null)
}

/** What the main switch does to the sound now. "On" needs audio that runs. */
export function switchText(state: State): string {
  const plays = state.plays && ` · ${state.plays}`
  if (!state.neutrafiEnabled) return `Off${plays}`
  // Older desktops do not say whether audio runs.
  if (state.processing === false || FAULTS.includes(state.effectState ?? ''))
    return effectNote(state) ?? 'Not running · press Start on the desktop'
  return `${state.bypassed ? 'Bypassed' : 'On'}${plays}`
}

/** A sample rate as devices name it: 44.1 kHz, 48 kHz. */
export function rateText(hz: number): string {
  return `${Number((hz / 1000).toFixed(1))} kHz`
}
